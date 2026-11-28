//! Launching the modern engine's `bb` for one group of tests. Everything a run writes is
//! in its own folder: the mods it mounts (links), saves, settings and logs. Nothing of the
//! player's is read or written but the game's own archives.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bb_test_core::game_queue::Ticket;
use bb_test_core::log_html::{self, Row};

use crate::interrupt;

/// Whether the page can reach the runner's HTTP server. Not yet: in `bb`, a request from
/// the page to `http://127.0.0.1` never completes, so UI parts send through the log.
pub const PAGE_REACHES_RUNNER: bool = false;

/// Where `bb`'s window goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
	/// Inside a headless gamescope (Linux): no window, and runs wait their turn for it.
	Gamescope,
	/// A normal window.
	Window,
}

pub struct Modern {
	pub bb: PathBuf,
	/// The game's `data` folder, else the one `bb` finds itself.
	pub data: Option<PathBuf>,
	pub display: Display,
	pub size: (u32, u32),
	/// Whether `bb` applies its fixes of bugs in the game's scripts. Off unless asked
	/// for: with them a test's output can differ from the original's wherever one applies.
	pub vanilla_fixes: bool,
}

/// The settings each launch starts from: a fresh file (`bb`'s defaults), with the fixes
/// of the game's scripts off unless `vanilla_fixes`.
fn settings(vanilla_fixes: bool) -> &'static str {
	if vanilla_fixes { "" } else { "fixes.vanilla = false\n" }
}

/// How a launch ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
	Done,
	TimedOut,
	Exited(String),
}

pub struct Launch {
	pub rows: Vec<Row>,
	pub ended: Ended,
	pub log: PathBuf,
	pub console: PathBuf,
}

impl Modern {
	/// Runs `bb` in `dir` (emptied first) with `mods` and the harness mod `harness`, until
	/// the tests are done, `bb` exits or `timeout` passes.
	pub fn launch(&self, dir: &Path, mods: &[PathBuf], harness: &[u8], timeout: Duration) -> Result<Launch, String> {
		if dir.exists() {
			fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
		}
		let mods_dir = dir.join("mods");
		fs::create_dir_all(&mods_dir).map_err(|e| format!("{}: {e}", mods_dir.display()))?;
		for m in mods {
			let name = m.file_name().ok_or_else(|| format!("{}: not a file", m.display()))?;
			let to = mods_dir.join(name);
			if to.exists() {
				return Err(format!("two mods named {}", name.to_string_lossy()));
			}
			link(m, &to)?;
		}
		let harness_path = mods_dir.join(bb_test_core::harness::ZIP_NAME);
		fs::write(&harness_path, harness).map_err(|e| format!("{}: {e}", harness_path.display()))?;
		let settings_path = dir.join("settings.toml");
		fs::write(&settings_path, settings(self.vanilla_fixes)).map_err(|e| format!("{}: {e}", settings_path.display()))?;

		let log = dir.join("logs/log.html");
		let console = dir.join("bb.log");
		let console_file = fs::File::create(&console).map_err(|e| format!("{}: {e}", console.display()))?;
		let mut command = self.command(dir, &mods_dir);
		command
			.stdin(Stdio::null())
			.stdout(console_file.try_clone().map_err(|e| e.to_string())?)
			.stderr(console_file);
		#[cfg(unix)]
		{
			use std::os::unix::process::CommandExt;
			command.process_group(0);
			let parent = std::process::id();
			// SAFETY: die_with_parent makes only async-signal-safe calls.
			unsafe { command.pre_exec(move || interrupt::die_with_parent(parent)) };
		}

		let _turn = match self.display {
			Display::Gamescope => Some(Ticket::wait(Duration::from_secs(3600))?),
			Display::Window => None,
		};
		let mut child = command.spawn().map_err(|e| format!("starting {}: {e}", self.bb.display()))?;
		// Ctrl-C or SIGTERM from here on ends the launch, not only bb-test.
		let _guard = interrupt::Guard::new(child.id());
		let deadline = Instant::now() + timeout;
		let ended = loop {
			std::thread::sleep(Duration::from_millis(500));
			if interrupt::interrupted() {
				stop(&mut child);
				return Err(interrupt::INTERRUPTED_ERROR.to_string());
			}
			if read_rows(&log).iter().any(|r| r.text.starts_with("PROBE_DONE")) {
				break Ended::Done;
			}
			if let Ok(Some(status)) = child.try_wait() {
				break Ended::Exited(status.to_string());
			}
			if Instant::now() >= deadline {
				break Ended::TimedOut;
			}
		};
		stop(&mut child);
		Ok(Launch { rows: read_rows(&log), ended, log, console })
	}

	fn command(&self, dir: &Path, mods_dir: &Path) -> Command {
		let mut command = match self.display {
			Display::Gamescope => {
				let (w, h) = (self.size.0.to_string(), self.size.1.to_string());
				let mut c = Command::new("gamescope");
				c.args(["--backend", "headless", "-W", &w, "-H", &h, "-w", &w, "-h", &h, "--"]).arg(&self.bb);
				c
			}
			Display::Window => Command::new(&self.bb),
		};
		command.args(["--mute", "--no-steam", "--mods-dir"]).arg(mods_dir);
		command.arg("--logs").arg(dir.join("logs"));
		command.arg("--saves").arg(dir.join("saves"));
		command.arg("--settings").arg(dir.join("settings.toml"));
		if let Some(data) = &self.data {
			command.arg("--data").arg(data);
		}
		// Errors go to the log, never to a window nobody can close.
		command.env("BB_ERROR_DIALOG", "0");
		command
	}
}

fn read_rows(log: &Path) -> Vec<Row> {
	fs::read(log).map(|page| log_html::rows(&String::from_utf8_lossy(&page))).unwrap_or_default()
}

/// A link to `from` at `to`, or a copy where links can't be made.
fn link(from: &Path, to: &Path) -> Result<(), String> {
	let from = fs::canonicalize(from).map_err(|e| format!("{}: {e}", from.display()))?;
	#[cfg(unix)]
	let linked = std::os::unix::fs::symlink(&from, to);
	#[cfg(not(unix))]
	let linked = fs::hard_link(&from, to);
	if linked.is_err() {
		fs::copy(&from, to).map_err(|e| format!("{} to {}: {e}", from.display(), to.display()))?;
	}
	Ok(())
}

/// Ends the launch: its whole process group on Unix (gamescope and what it started),
/// waiting for every process in it to go, even when the one bb-test started has exited.
fn stop(child: &mut Child) {
	#[cfg(unix)]
	{
		let group = format!("-{}", child.id());
		let signal = |sig: &str| Command::new("kill").args([sig, "--", &group]).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
		signal("-TERM");
		let deadline = Instant::now() + Duration::from_secs(15);
		loop {
			// Reap the one we started once it's gone: until then it counts as in the group.
			let _ = child.try_wait();
			if !signal("-0") {
				break;
			}
			if Instant::now() >= deadline {
				signal("-KILL");
				break;
			}
			std::thread::sleep(Duration::from_millis(200));
		}
	}
	let _ = child.kill();
	let _ = child.wait();
}

#[cfg(test)]
mod tests {
	/// `bb` reads `fixes.vanilla = false` as the fixes off (bb-app's settings).
	#[test]
	fn fixes_are_off_unless_asked_for() {
		assert_eq!(super::settings(false), "fixes.vanilla = false\n");
		assert_eq!(super::settings(true), "");
	}
}
