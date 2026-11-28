//! The engines a run launches, and what a launch gives back.

use std::path::{Path, PathBuf};
use std::time::Duration;

use bb_test_core::log_html::Row;

use crate::modern::{self, Modern};
#[cfg(target_os = "linux")]
use crate::original::Original;

/// How a launch ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
	Done,
	TimedOut,
	/// The game ended before the tests were done; how.
	Exited(String),
}

pub struct Launch {
	pub rows: Vec<Row>,
	pub ended: Ended,
	/// The game's log.
	pub log: PathBuf,
	/// The launched process's output.
	pub console: PathBuf,
	/// What went wrong around the launch, for every test in it: the original's files not
	/// put back as they were.
	pub problems: Vec<String>,
}

pub enum Engine {
	Modern(Modern),
	#[cfg(target_os = "linux")]
	Original(Box<Original>),
}

impl Engine {
	/// The engine as recorded outputs name it.
	pub fn name(&self) -> &'static str {
		match self {
			Engine::Modern(_) => "the modern engine",
			#[cfg(target_os = "linux")]
			Engine::Original(_) => "the original game",
		}
	}

	/// Its short name, as `--engine` takes it.
	pub fn id(&self) -> &'static str {
		match self {
			Engine::Modern(_) => "modern",
			#[cfg(target_os = "linux")]
			Engine::Original(_) => "original",
		}
	}

	/// Whether a test's UI part can reach the runner's HTTP server.
	pub fn page_reaches_runner(&self) -> bool {
		match self {
			Engine::Modern(_) => modern::PAGE_REACHES_RUNNER,
			#[cfg(target_os = "linux")]
			Engine::Original(_) => true,
		}
	}

	/// The output of the headless gamescope a launch in `dir` runs in, if its UI part can
	/// ask for screenshots of it.
	pub fn gamescope_log(&self, dir: &Path) -> Option<PathBuf> {
		match self {
			// Its page can't reach the runner to ask.
			Engine::Modern(_) => None,
			#[cfg(target_os = "linux")]
			Engine::Original(_) => Some(dir.join(crate::original::LAUNCHER_LOG)),
		}
	}

	pub fn launch(&self, dir: &Path, mods: &[PathBuf], harness: &[u8], timeout: Duration) -> Result<Launch, String> {
		match self {
			Engine::Modern(modern) => modern.launch(dir, mods, harness, timeout),
			#[cfg(target_os = "linux")]
			Engine::Original(original) => original.launch(dir, mods, harness, timeout),
		}
	}
}
