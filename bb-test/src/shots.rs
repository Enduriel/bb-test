//! Screenshots a test's UI part asks for (`BbTest.shot` in harness.js): the whole output
//! of the headless gamescope the game runs in, written by `gamescopectl`.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long `gamescopectl`, and then the file's writing, may take.
const WAIT: Duration = Duration::from_secs(15);

/// Where a launch's screenshots go, and the gamescope that takes them.
#[derive(Clone, Debug)]
pub struct Shots {
	/// The folder the screenshots are written into, as `<name>.png`.
	pub dir: PathBuf,
	/// The launch's gamescope's output, which names its Wayland display.
	pub gamescope_log: PathBuf,
}

impl Shots {
	/// Takes the screenshot `name`; the file once it's written.
	pub fn take(&self, name: &str) -> Result<PathBuf, String> {
		if !is_name(name) {
			return Err(format!("not a screenshot's name: {name:?} (letters, digits, `_`, `-` and `.`)"));
		}
		let log = fs::read_to_string(&self.gamescope_log).unwrap_or_default();
		let display = display(&log).ok_or("the launch's gamescope hasn't named its display")?;
		fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
		let path = self.dir.join(format!("{name}.png"));
		let _ = fs::remove_file(&path);
		// gamescopectl finds its gamescope by this variable; its default, gamescope-0, may
		// be another session's.
		let mut child = Command::new("gamescopectl")
			.arg("screenshot")
			.arg(&path)
			.env("GAMESCOPE_WAYLAND_DISPLAY", display)
			.stdin(Stdio::null())
			.stdout(Stdio::null())
			.stderr(Stdio::null())
			.spawn()
			.map_err(|e| format!("gamescopectl: {e}"))?;
		let deadline = Instant::now() + WAIT;
		while child.try_wait().is_ok_and(|status| status.is_none()) {
			if Instant::now() >= deadline {
				let _ = child.kill();
				let _ = child.wait();
				return Err("gamescopectl didn't answer".to_string());
			}
			std::thread::sleep(Duration::from_millis(50));
		}
		// gamescope writes the file on a thread of its own: wait until its size settles.
		let deadline = Instant::now() + WAIT;
		let mut last = None;
		while Instant::now() < deadline {
			let size = fs::metadata(&path).ok().map(|m| m.len()).filter(|&size| size > 0);
			if size.is_some() && size == last {
				return Ok(path);
			}
			last = size;
			std::thread::sleep(Duration::from_millis(200));
		}
		Err("gamescope wrote no screenshot".to_string())
	}
}

/// Whether `name` can name a screenshot's file: no path in it.
fn is_name(name: &str) -> bool {
	!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

/// The Wayland display the gamescope whose output is `log` runs, e.g. `gamescope-1`.
fn display(log: &str) -> Option<&str> {
	const BEFORE: &str = "Running compositor on wayland display '";
	let rest = &log[log.rfind(BEFORE)? + BEFORE.len()..];
	rest.split_once('\'').map(|(display, _)| display)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_display_is_the_last_one_named() {
		let log = "[gamescope] [Info]  wlserver: Running compositor on wayland display 'gamescope-0'\nx\n[gamescope] [Info]  wlserver: Running compositor on wayland display 'gamescope-3'\n";
		assert_eq!(display(log), Some("gamescope-3"));
		assert_eq!(display("starting"), None);
		assert_eq!(display("Running compositor on wayland display 'gamesc"), None);
	}

	#[test]
	fn names_hold_no_path() {
		assert!(is_name("menu-1.after_load"));
		for name in ["", "a/b", "a b", "..\\x", "é"] {
			assert!(!is_name(name), "{name}");
		}
	}

	#[test]
	fn a_launch_without_a_gamescope_takes_none() {
		let dir = std::env::temp_dir().join(format!("bb-test-shots-{}", std::process::id()));
		let shots = Shots { dir: dir.join("shots"), gamescope_log: dir.join("launcher.log") };
		assert!(shots.take("a").unwrap_err().contains("display"));
		assert!(shots.take("a/b").unwrap_err().contains("name"));
		assert!(!dir.exists());
	}
}
