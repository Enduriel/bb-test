//! The original's processes, read from Linux's `/proc`: the game's, those left in its Wine
//! prefix, and signals to them.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use super::paths::GAME_EXE;

pub const SIGTERM: i32 = 15;
pub const SIGKILL: i32 = 9;

unsafe extern "C" {
	fn kill(pid: i32, sig: i32) -> i32;
}

/// Sends `sig` to `pid` (a negative one: its process group); whether it was delivered.
pub fn signal(pid: i32, sig: i32) -> bool {
	// SAFETY: kill takes plain numbers.
	unsafe { kill(pid, sig) == 0 }
}

/// The processes but this one, as pids.
fn pids() -> Vec<u32> {
	let own = std::process::id();
	let Ok(entries) = fs::read_dir("/proc") else { return Vec::new() };
	entries.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).filter(|&p| p != own).collect()
}

fn cmdline(pid: u32) -> Option<Vec<u8>> {
	fs::read(format!("/proc/{pid}/cmdline")).ok()
}

/// The game's processes: every one with the path of its executable among its arguments
/// (Proton's, Wine's, the game's, and the gamescope that runs it). The path's last part
/// must be the executable's name: a shell or `pgrep` with the bare name, or the name
/// inside a longer argument, isn't the game.
pub fn game_pids() -> Vec<u32> {
	pids().into_iter().filter(|&p| cmdline(p).is_some_and(|c| names_game(&c))).collect()
}

fn names_game(cmdline: &[u8]) -> bool {
	cmdline.split(|&b| b == 0).any(|arg| {
		let arg = String::from_utf8_lossy(arg);
		match arg.rsplit_once(['/', '\\']) {
			Some((_, last)) => last.eq_ignore_ascii_case(GAME_EXE),
			None => false,
		}
	})
}

/// Whether a game runs inside a headless gamescope. Only the runners start one, so when
/// no run is ahead in the queue it's the leftover of a run that died before its cleanup.
/// A game the player started is never headless.
pub fn headless_game() -> bool {
	game_pids().into_iter().any(|p| {
		cmdline(p).is_some_and(|c| {
			let args: Vec<&[u8]> = c.split(|&b| b == 0).collect();
			args.first().is_some_and(|a| a.ends_with(b"gamescope")) && args.windows(2).any(|w| w == [b"--backend".as_slice(), b"headless"])
		})
	})
}

/// When `pid` started (`/proc/<pid>/stat`'s 22nd field, in clock ticks since boot): with
/// the pid, a process's identity.
fn start_time(pid: u32) -> Option<u64> {
	let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
	stat.rsplit_once(')')?.1.split_whitespace().nth(19)?.parse().ok()
}

/// The processes in the Wine prefix `prefix` (wineserver, winedevice.exe, ...), with when
/// each started.
fn prefix_processes(prefix: &Path) -> Vec<(u32, u64)> {
	let mut want = b"WINEPREFIX=".to_vec();
	want.extend_from_slice(prefix.as_os_str().as_encoded_bytes());
	let trim = |s: &[u8]| -> Vec<u8> {
		let mut s = s.to_vec();
		while s.last() == Some(&b'/') {
			s.pop();
		}
		s
	};
	let want = trim(&want);
	pids()
		.into_iter()
		.filter(|&p| fs::read(format!("/proc/{p}/environ")).is_ok_and(|env| env.split(|&b| b == 0).any(|e| trim(e) == want)))
		.filter_map(|p| Some((p, start_time(p)?)))
		.collect()
}

/// Stops the game: the launch's process group `group` (gamescope and what it started),
/// then every game process, politely first.
pub fn kill_game(group: Option<u32>) {
	if let Some(group) = group {
		signal(-(group as i32), SIGTERM);
	}
	for sig in [SIGTERM, SIGKILL] {
		for pid in game_pids() {
			signal(pid as i32, sig);
		}
		let deadline = Instant::now() + Duration::from_secs(15);
		while Instant::now() < deadline && !game_pids().is_empty() {
			std::thread::sleep(Duration::from_millis(500));
		}
		if game_pids().is_empty() {
			break;
		}
	}
	if let Some(group) = group {
		signal(-(group as i32), SIGKILL);
	}
	let left = game_pids();
	if !left.is_empty() {
		eprintln!("!! game processes still alive after SIGKILL: {left:?}");
	}
}

/// Once the game is gone, stops what Wine leaves in the prefix: each run otherwise leaks a
/// `winedevice.exe` that outlives its wineserver. Only processes from before now: a run
/// that skipped the queue may be starting the game.
pub fn kill_wine_leftovers(prefix: &Path) {
	if !game_pids().is_empty() {
		return;
	}
	let before = prefix_processes(prefix);
	let old = || -> Vec<u32> {
		let now = prefix_processes(prefix);
		now.into_iter().filter(|p| before.contains(p)).map(|(pid, _)| pid).collect()
	};
	// The wineserver's own shutdown first.
	let deadline = Instant::now() + Duration::from_secs(10);
	while Instant::now() < deadline && !old().is_empty() {
		std::thread::sleep(Duration::from_millis(500));
	}
	for sig in [SIGTERM, SIGKILL] {
		let pids = old();
		if pids.is_empty() {
			return;
		}
		for pid in pids {
			signal(pid as i32, sig);
		}
		std::thread::sleep(Duration::from_secs(2));
	}
}

/// Whether a Steam client runs: the game's Steam API needs one, and without it the game
/// would ask Steam to start it (in a window, with sound).
pub fn steam_running() -> bool {
	pids().into_iter().any(|p| fs::read_to_string(format!("/proc/{p}/comm")).is_ok_and(|c| c.trim() == "steam"))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_games_command_lines() {
		let line = |args: &[&str]| args.join("\0").into_bytes();
		assert!(names_game(&line(&["gamescope", "--", "/s/proton", "run", "/s/common/Battle Brothers/win32/BattleBrothers.exe"])));
		assert!(names_game(&line(&["C:\\Battle Brothers\\win32\\BattleBrothers.exe"])));
		assert!(!names_game(&line(&["pgrep", "-f", "BattleBrothers.exe"])));
		assert!(!names_game(&line(&["bash", "-c", "pgrep -af 'BattleBrothers.exe|wine' /x/BattleBrothers.exe.log"])));
	}

	#[test]
	fn this_process_is_never_listed() {
		assert!(!pids().contains(&std::process::id()));
		assert!(start_time(std::process::id()).is_some());
	}

	#[test]
	fn a_prefixs_processes_are_found_by_their_environment() {
		let prefix = std::env::temp_dir().join(format!("bb-test-prefix-{}", std::process::id()));
		let mut child = std::process::Command::new("sleep").arg("30").env("WINEPREFIX", format!("{}/", prefix.display())).spawn().unwrap();
		let found = prefix_processes(&prefix);
		assert_eq!(found.iter().map(|p| p.0).collect::<Vec<_>>(), [child.id()]);
		child.kill().unwrap();
		child.wait().unwrap();
		assert!(prefix_processes(&prefix).is_empty());
	}
}
