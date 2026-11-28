//! Launching the original game for one group of tests, on Linux: Steam's Windows build
//! run directly through Proton inside a headless gamescope (no window), its sound sent to
//! a throwaway null sink (none on the player's speakers). Steam must be running.
//!
//! The original has one `data/` folder and one settings and saves folder, the player's,
//! so a run changes them for its time and puts them back ([`held_mods`],
//! [`player_files`]), checking afterwards that `data/`, `savegames/` and `config.cfg` are
//! as it found them. Runs take turns with every other run of the game on the machine
//! (the shared game queue), and an interrupted run's leftovers are put back by the next
//! one before it starts, or by `bb-test restore`.

/// `println!` and `eprintln!` that never panic: a run's output may be a closed pipe or a
/// terminal that's gone, and putting the player's files back must go on all the same.
macro_rules! say {
	($($arg:tt)*) => {{
		use std::io::Write;
		let _ = writeln!(std::io::stdout(), $($arg)*);
	}};
}
macro_rules! warn {
	($($arg:tt)*) => {{
		use std::io::Write;
		let _ = writeln!(std::io::stderr(), $($arg)*);
	}};
}

mod files;
mod held_mods;
mod paths;
pub mod player_files;
mod process;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use bb_test_core::game_queue::{self, Ticket};
use bb_test_core::log_html;

use crate::interrupt::{self, Shield};
use crate::launch::{Ended, Launch};
use held_mods::RunMod;
use paths::{GAME_EXE, Paths};

/// The game's Steam app id, as the game's Steam API reads it.
const APP_ID: &str = "365360";
/// The null sink the game's sound goes to.
const NULL_SINK: &str = "bb_probe_null";
/// gamescope's and Proton's output, in a launch's folder.
pub const LAUNCHER_LOG: &str = "launcher.log";
/// How long a run waits for its turn with the game.
const QUEUE_WAIT: Duration = Duration::from_secs(3600);
/// How long a headless game with no run ahead of ours may stay before it's cleared as a
/// dead run's leftover.
const LEFTOVER_GRACE: Duration = Duration::from_secs(30);

pub struct Original {
	paths: Paths,
	/// gamescope's screen (its output and the nested one).
	pub size: (u32, u32),
}

impl Original {
	/// The original whose data folder is `data`, run by Steam's client in `steam`.
	pub fn new(data: &Path, steam: &Path, size: (u32, u32)) -> Result<Original, String> {
		Ok(Original { paths: Paths::new(data, steam)?, size })
	}

	/// Runs the game with `mods` (zips; the installed Modern Hooks is always loaded) and
	/// the harness mod `harness` until the tests are done, the game exits or `timeout`
	/// passes; `dir` (emptied first) gets the log and the launcher's output.
	pub fn launch(&self, dir: &Path, mods: &[PathBuf], harness: &[u8], timeout: Duration) -> Result<Launch, String> {
		if dir.exists() {
			fs::remove_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
		}
		fs::create_dir_all(dir.join("logs")).map_err(|e| format!("{}: {e}", dir.display()))?;
		let paths = &self.paths;
		let run_mods = held_mods::classify(paths, mods)?;
		if !process::steam_running() {
			return Err("Steam isn't running: the original needs it (start Steam, then run again)".to_string());
		}
		let _turn = Ticket::wait(QUEUE_WAIT)?;
		wait_for_the_game(&paths.prefix(), Instant::now() + QUEUE_WAIT)?;
		// From here on the player's files are changed: a signal ends the launch, never the
		// cleanup.
		let _shield = Shield::new();
		let _saves_lock = player_files::lock_saves(paths)?;
		recover(paths, !run_mods.is_empty())?;
		if !held_mods::has_modern_hooks(&paths.data) {
			return Err(format!("Modern Hooks isn't in {} (the harness needs it)", paths.data.display()));
		}
		let before = player_files::untouched(paths)?;

		let mut run = Run::new(paths, !run_mods.is_empty());
		let console = dir.join(LAUNCHER_LOG);
		let watched = run.start(&run_mods, harness, &console, self.size).and_then(|()| run.watch(timeout));
		run.clean_up();
		let mut problems = std::mem::take(&mut run.problems);
		problems.extend(player_files::check_untouched(paths, &before));
		for problem in &problems {
			warn!("!! {problem}");
		}
		let log = dir.join("logs/log.html");
		if let Err(e) = fs::copy(&paths.log, &log) {
			problems.push(format!("the game's log couldn't be kept ({}: {e})", paths.log.display()));
		}
		let (ended, rows) = watched?;
		if interrupt::interrupted() {
			return Err(interrupt::INTERRUPTED_ERROR.to_string());
		}
		Ok(Launch { rows, ended, log, console, problems })
	}

	/// Puts back what interrupted runs left: the mods, the run's copies and harness, the
	/// settings, saves and mod settings, whatever their age, then stops what Wine left.
	/// Refused while a run holds or waits for the game: what's there is that run's, and
	/// it puts it back itself. It holds the queue meanwhile, so none starts.
	pub fn restore(&self) -> Result<(), String> {
		if !process::game_pids().is_empty() {
			return Err("the game is running; close it first".to_string());
		}
		let refused = || "a run of the game holds or waits for its turn (the game queue): it puts back what it changed itself; run `bb-test restore` once it's done".to_string();
		if game_queue::busy() {
			return Err(refused());
		}
		let _turn = Ticket::wait(Duration::ZERO).map_err(|_| refused())?;
		let paths = &self.paths;
		held_mods::remove_harness(paths);
		held_mods::remove(paths)?;
		held_mods::remove_loose(paths)?;
		held_mods::restore(paths)?;
		player_files::restore_config(paths)?;
		player_files::restore_saves(paths, true)?;
		// After the saves: their restore removes what the run wrote.
		player_files::restore_mod_settings(paths)?;
		process::kill_wine_leftovers(&paths.prefix());
		say!("restored");
		Ok(())
	}
}

/// Waits until no game runs. A headless one that stays [`LEFTOVER_GRACE`] while this run
/// is first in line is a dead run's, and is cleared.
fn wait_for_the_game(prefix: &Path, deadline: Instant) -> Result<(), String> {
	let mut leftover_since = None;
	let mut said = false;
	while !process::game_pids().is_empty() {
		if process::headless_game() {
			let since = *leftover_since.get_or_insert_with(Instant::now);
			if since.elapsed() >= LEFTOVER_GRACE {
				say!("  clearing a headless game left by a dead run");
				process::kill_game(None);
				process::kill_wine_leftovers(prefix);
				leftover_since = None;
				continue;
			}
		} else {
			leftover_since = None;
			if !said {
				say!("  Battle Brothers is running; waiting until it's closed");
				said = true;
			}
		}
		if Instant::now() >= deadline {
			return Err("Battle Brothers stayed running; close it first".to_string());
		}
		std::thread::sleep(Duration::from_secs(2));
	}
	Ok(())
}

/// Puts back what an interrupted run left before this one starts. A run with mods
/// (`with_mods`) can't start while an old snapshot of the saves or held mod settings are
/// unresolved.
fn recover(paths: &Paths, with_mods: bool) -> Result<(), String> {
	if paths.config_backup.exists() {
		say!("  found config.cfg kept by an interrupted run; restoring it first");
		player_files::restore_config(paths)?;
	}
	if paths.saves_backup.exists() {
		say!("  found savegames/ kept by an interrupted run; restoring it first");
		player_files::restore_saves(paths, false)?;
		if paths.saves_backup.exists() && with_mods {
			return Err(format!("{} is still there; resolve it (bb-test restore) before another run with mods", paths.saves_backup.display()));
		}
	}
	if paths.held_settings.exists() || paths.held_settings_state.exists() {
		say!("  found mod-settings files held by an interrupted run; restoring them first");
		player_files::restore_mod_settings(paths)?;
		if (paths.held_settings.exists() || paths.held_settings_state.exists()) && with_mods {
			return Err(format!("{} is still there; resolve it (bb-test restore) before another run with mods", paths.held_settings.display()));
		}
	}
	if paths.with_mods_state.exists() {
		say!("  found mods copied in by an interrupted run; removing them first");
		held_mods::remove(paths)?;
	}
	if paths.with_loose_state.exists() {
		say!("  found loose files placed by an interrupted run; removing them first");
		held_mods::remove_loose(paths)?;
	}
	held_mods::remove_harness(paths);
	if paths.held_mods.exists() {
		say!("  found mods held by an interrupted run; restoring them first");
		held_mods::restore(paths)?;
		if paths.held_mods.exists() {
			return Err(format!("couldn't fully restore {}; resolve it by hand", paths.held_mods.display()));
		}
	}
	Ok(())
}

/// One launch's changes to the player's install, undone by [`Run::clean_up`]: when the
/// launch is over, and also if the run ends some other way (a panic), when it's dropped.
struct Run<'a> {
	paths: &'a Paths,
	/// Whether mods besides Modern Hooks are loaded: the saves are then snapshotted and
	/// the mods' settings held aside.
	with_mods: bool,
	child: Option<Child>,
	/// The null sink's module.
	sink: Option<String>,
	problems: Vec<String>,
	cleaned_up: bool,
}

impl Drop for Run<'_> {
	fn drop(&mut self) {
		self.clean_up();
		for problem in &self.problems {
			warn!("!! {problem}");
		}
	}
}

impl<'a> Run<'a> {
	fn new(paths: &'a Paths, with_mods: bool) -> Run<'a> {
		Run { paths, with_mods, child: None, sink: None, problems: Vec::new(), cleaned_up: false }
	}

	fn start(&mut self, mods: &[RunMod], harness: &[u8], console: &Path, size: (u32, u32)) -> Result<(), String> {
		self.prepare(mods, harness)?;
		self.spawn(console, size)
	}

	/// Changes the player's files for the run: the settings kept, the saves snapshotted,
	/// the installed mods held aside, the run's mods and the harness put in.
	fn prepare(&mut self, mods: &[RunMod], harness: &[u8]) -> Result<(), String> {
		let step = |done: Result<(), String>| -> Result<(), String> {
			done?;
			if interrupt::interrupted() { Err(interrupt::INTERRUPTED_ERROR.to_string()) } else { Ok(()) }
		};
		let paths = self.paths;
		step(player_files::protect_config(paths))?;
		if self.with_mods {
			// Before the snapshot, which then leaves them out; its restore removes the
			// settings the run writes before these come back.
			step(player_files::hold_mod_settings(paths))?;
			step(player_files::protect_saves(paths))?;
			say!("  savegames/ snapshotted (mods are loaded)");
		}
		step(held_mods::hold(paths))?;
		step(held_mods::install(paths, mods))?;
		step(held_mods::place_harness(paths, harness))
	}

	/// Starts the game, hidden and muted.
	fn spawn(&mut self, console: &Path, size: (u32, u32)) -> Result<(), String> {
		let paths = self.paths;
		self.sink = Some(load_null_sink()?);
		let launcher = fs::File::create(console).map_err(|e| format!("{}: {e}", console.display()))?;
		let proton = paths.proton()?;
		let (w, h) = (size.0.to_string(), size.1.to_string());
		let mut command = Command::new("gamescope");
		command
			.args(["--backend", "headless", "-W", &w, "-H", &h, "-w", &w, "-h", &h, "--"])
			.arg(&proton)
			.arg("run")
			.arg(paths.game.join("win32").join(GAME_EXE))
			.current_dir(paths.game.join("win32"))
			.env("SteamAppId", APP_ID)
			.env("SteamGameId", APP_ID)
			.env("STEAM_COMPAT_DATA_PATH", &paths.compat)
			.env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &paths.steam)
			.env("PULSE_SINK", NULL_SINK)
			.stdin(Stdio::null())
			.stdout(launcher.try_clone().map_err(|e| e.to_string())?)
			.stderr(launcher);
		{
			use std::os::unix::process::CommandExt;
			command.process_group(0);
			let parent = std::process::id();
			// SAFETY: die_with_parent makes only async-signal-safe calls.
			unsafe { command.pre_exec(move || interrupt::die_with_parent(parent)) };
		}
		self.child = Some(command.spawn().map_err(|e| format!("starting gamescope: {e}"))?);
		say!("  launched hidden and muted; waiting for the tests");
		Ok(())
	}

	/// Reads the game's log until the tests are done, the game exits or `timeout` passes.
	fn watch(&mut self, timeout: Duration) -> Result<(Ended, Vec<log_html::Row>), String> {
		let child = self.child.as_mut().expect("started");
		let _guard = interrupt::Guard::new(child.id());
		let launched = SystemTime::now() - Duration::from_secs(1);
		let deadline = Instant::now() + timeout;
		let paths = self.paths;
		let read = || -> Vec<log_html::Row> {
			let fresh = fs::metadata(&paths.log).and_then(|m| m.modified()).is_ok_and(|t| t >= launched);
			if !fresh {
				return Vec::new();
			}
			fs::read(&paths.log).map(|page| log_html::rows(&String::from_utf8_lossy(&page))).unwrap_or_default()
		};
		let mut seen_game = false;
		loop {
			std::thread::sleep(Duration::from_secs(1));
			if interrupt::interrupted() {
				return Ok((Ended::Exited("interrupted".to_string()), read()));
			}
			let alive = !process::game_pids().is_empty();
			seen_game |= alive;
			let rows = read();
			if rows.iter().any(|r| r.text.starts_with("PROBE_DONE")) {
				return Ok((Ended::Done, rows));
			}
			if seen_game && !alive {
				return Ok((Ended::Exited("the game exited".to_string()), rows));
			}
			if let Ok(Some(status)) = child.try_wait()
				&& !alive
			{
				return Ok((Ended::Exited(format!("gamescope exited ({status})")), rows));
			}
			if Instant::now() >= deadline {
				return Ok((Ended::TimedOut, rows));
			}
		}
	}

	/// Stops the game and puts back everything [`Run::start`] changed, as far as it got,
	/// once. Each step runs even if one before it failed; failures go to `problems`.
	fn clean_up(&mut self) {
		if std::mem::replace(&mut self.cleaned_up, true) {
			return;
		}
		let paths = self.paths;
		// Only a game this run started: before that, none ran (the run waited for that).
		if let Some(mut child) = self.child.take() {
			process::kill_game(Some(child.id()));
			let _ = child.kill();
			let _ = child.wait();
			process::kill_wine_leftovers(&paths.prefix());
		}
		let mut check = |done: Result<(), String>| {
			if let Err(e) = done {
				self.problems.push(e);
			}
		};
		// After the game is gone: it may write its settings as it exits.
		check(player_files::restore_config(paths));
		if self.with_mods {
			check(player_files::restore_saves(paths, true));
			check(player_files::restore_mod_settings(paths));
		}
		if let Some(module) = self.sink.take() {
			let _ = Command::new("pactl").args(["unload-module", &module]).stdout(Stdio::null()).stderr(Stdio::null()).status();
		}
		held_mods::remove_harness(paths);
		// Before the held mods come back: a copy may have an installed mod's name.
		check(held_mods::remove(paths));
		check(held_mods::restore(paths));
	}
}

/// Loads a throwaway PulseAudio/PipeWire sink for the game's sound; its module id. The
/// game never starts without one: its sound would reach the player's speakers.
fn load_null_sink() -> Result<String, String> {
	// One left by a run that died before its cleanup (this run holds the queue, so no
	// other run uses it): unloaded, not stacked.
	if let Ok(out) = Command::new("pactl").args(["list", "short", "modules"]).output() {
		for line in String::from_utf8_lossy(&out.stdout).lines() {
			let mut fields = line.split('\t');
			let (Some(id), Some("module-null-sink"), Some(args)) = (fields.next(), fields.next(), fields.next()) else { continue };
			if args.split_whitespace().any(|a| a == format!("sink_name={NULL_SINK}")) {
				let _ = Command::new("pactl").args(["unload-module", id]).status();
			}
		}
	}
	let out = Command::new("pactl")
		.args(["load-module", "module-null-sink", &format!("sink_name={NULL_SINK}"), "sink_properties=device.description=BbProbeNull"])
		.output()
		.map_err(|e| format!("pactl (to mute the game): {e}"))?;
	let module = String::from_utf8_lossy(&out.stdout).trim().to_string();
	if !out.status.success() || module.is_empty() {
		return Err(format!("couldn't load a null sink to mute the game: {}", String::from_utf8_lossy(&out.stderr).trim()));
	}
	Ok(module)
}

#[cfg(test)]
mod tests {
	use super::*;
	use player_files::tests::fake;

	#[test]
	fn a_run_that_panics_still_puts_everything_back() {
		let (root, paths) = fake("panic");
		for name in ["mod_modern_hooks-0.7.0.zip", "mod_msu.zip", "mod_other.zip"] {
			fs::write(paths.data.join(name), name).unwrap();
		}
		fs::write(paths.saves.join("campaign.sav"), "mine").unwrap();
		fs::write(paths.saves.join("MSU#mod_msu#ModSettings.sav"), "settings").unwrap();
		let before = player_files::untouched(&paths).unwrap();
		let mods = held_mods::classify(&paths, &[paths.data.join("mod_msu.zip")]).unwrap();
		let unwound = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
			let mut run = Run::new(&paths, true);
			run.prepare(&mods, b"zip").unwrap();
			assert!(paths.held_mods.join("mod_other.zip").exists() && paths.data.join(bb_test_core::harness::ZIP_NAME).exists());
			// What the game and its mods do meanwhile.
			fs::write(&paths.config, [9u8]).unwrap();
			fs::write(paths.saves.join("campaign.sav"), "overwritten").unwrap();
			fs::write(paths.saves.join("MSU#mod_msu#ModSettings.sav"), "defaults").unwrap();
			panic!("in the middle of a run");
		}));
		assert!(unwound.is_err());
		assert_eq!(player_files::check_untouched(&paths, &before), Vec::<String>::new());
		for left in [&paths.held_mods, &paths.with_mods_state, &paths.config_backup, &paths.saves_backup, &paths.held_settings, &paths.held_settings_state] {
			assert!(!left.exists(), "{}", left.display());
		}
		fs::remove_dir_all(&root).unwrap();
	}
}
