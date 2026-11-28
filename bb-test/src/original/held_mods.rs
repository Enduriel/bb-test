//! The mods in the original's `data/` around a run: every installed mod but Modern Hooks
//! is held aside, the mods the run names are copied in, and the harness is added. After
//! the run, the copies and the harness go and the installed mods come back.
//!
//! Every step can be undone after an interruption: holding is a rename into
//! [`Paths::held_mods`] (never over a file), and each copy is recorded (name, sha256) in
//! [`Paths::with_mods_state`] before it lands, and removed only while it still has the
//! recorded content, so a file of the player's is never deleted.

use std::fs;
use std::path::{Path, PathBuf};

use bb_test_core::json::Value;

use super::files::{self, Record};
use super::paths::Paths;

const MODERN_HOOKS: &str = "mod_modern_hooks";
/// The runners' harness mods: bb-test's and the earlier probe runner's.
const HARNESSES: [&str; 2] = [bb_test_core::harness::ZIP_NAME, "mod_zz_bb_probe.zip"];
/// The suffix of a copy in flight (renamed into place once whole).
const COPY_TMP: &str = ".bb_probe_copy.tmp";

/// What a run holds aside: every file in `data/` but the game's archives, Modern Hooks
/// (the harness needs it) and the runners' own files.
fn held_by_default(name: &str) -> bool {
	!((name.starts_with("data_") && name.ends_with(".dat"))
		|| name.starts_with(MODERN_HOOKS)
		|| HARNESSES.contains(&name)
		|| name.ends_with(COPY_TMP))
}

/// A mod a run loads, besides Modern Hooks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunMod {
	/// An installed one, by file name: copied from where it's held.
	Installed(String),
	/// A zip from elsewhere.
	File(PathBuf),
}

impl RunMod {
	fn name(&self) -> String {
		match self {
			RunMod::Installed(name) => name.clone(),
			RunMod::File(path) => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
		}
	}
}

/// The run's mods: `mods` (zips, as resolved for either engine) sorted into installed
/// ones and others; the installed Modern Hooks stays where it is.
pub fn classify(paths: &Paths, mods: &[PathBuf]) -> Result<Vec<RunMod>, String> {
	let mut out: Vec<RunMod> = Vec::new();
	for path in mods {
		let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
		let dir = path.parent().and_then(|d| fs::canonicalize(d).ok());
		let installed = [&paths.data, &paths.held_mods].iter().any(|d| fs::canonicalize(d).ok() == dir && dir.is_some());
		let run_mod = match (name.starts_with(MODERN_HOOKS), installed) {
			(true, true) => continue,
			(true, false) => {
				return Err(format!("{}: the original runs with the installed Modern Hooks; another one can't be added", path.display()));
			}
			(false, true) => RunMod::Installed(name.clone()),
			(false, false) => RunMod::File(path.clone()),
		};
		if !held_by_default(&name) {
			return Err(format!("{}: a name the runner keeps or owns in data/", path.display()));
		}
		if out.iter().any(|m| m.name() == name) {
			return Err(format!("two mods named {name}"));
		}
		out.push(run_mod);
	}
	Ok(out)
}

/// Moves every installed mod but Modern Hooks out of `data/`.
pub fn hold(paths: &Paths) -> Result<(), String> {
	fs::create_dir(&paths.held_mods).map_err(|e| format!("{}: {e}", paths.held_mods.display()))?;
	let mut names: Vec<String> = fs::read_dir(&paths.data)
		.map_err(|e| format!("{}: {e}", paths.data.display()))?
		.flatten()
		.filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
		.map(|e| e.file_name().to_string_lossy().into_owned())
		.filter(|n| held_by_default(n))
		.collect();
	names.sort();
	for name in &names {
		fs::rename(paths.data.join(name), paths.held_mods.join(name)).map_err(|e| format!("holding {name} aside: {e}"))?;
	}
	println!("  held {} mod(s) aside; kept Modern Hooks", names.len());
	Ok(())
}

/// Moves the held mods back into `data/`; never over a file that reappeared there.
pub fn restore(paths: &Paths) -> Result<(), String> {
	if !paths.held_mods.exists() {
		return Ok(());
	}
	let mut entries: Vec<_> = fs::read_dir(&paths.held_mods).map_err(|e| format!("{}: {e}", paths.held_mods.display()))?.flatten().collect();
	entries.sort_by_key(|e| e.file_name());
	for entry in entries {
		let to = paths.data.join(entry.file_name());
		if to.exists() {
			eprintln!("!! not restoring {}: already in data/ (left in {})", entry.file_name().to_string_lossy(), paths.held_mods.display());
			continue;
		}
		fs::rename(entry.path(), &to).map_err(|e| format!("restoring {}: {e}", to.display()))?;
	}
	if fs::read_dir(&paths.held_mods).map(|mut d| d.next().is_none()).unwrap_or(false) {
		fs::remove_dir(&paths.held_mods).map_err(|e| format!("{}: {e}", paths.held_mods.display()))?;
		println!("  mods restored");
	}
	Ok(())
}

/// Copies the run's mods into `data/` (after [`hold`]). Never overwrites anything.
pub fn install(paths: &Paths, mods: &[RunMod]) -> Result<(), String> {
	let mut records = files::read_records(&paths.with_mods_state)?;
	for run_mod in mods {
		let name = run_mod.name();
		let from = match run_mod {
			RunMod::Installed(name) => paths.held_mods.join(name),
			RunMod::File(path) => path.clone(),
		};
		let to = paths.data.join(&name);
		if to.exists() {
			return Err(format!("{name} already exists in data/; not overwriting it"));
		}
		let sha256 = files::sha256(&from).map_err(|e| format!("{}: {e}", from.display()))?;
		// Recorded first: from here on an interruption is undone by `remove`.
		records.push(Record { name: name.clone(), sha256: sha256.clone() });
		files::write_records(&paths.with_mods_state, &records)?;
		let tmp = paths.data.join(format!("{name}{COPY_TMP}"));
		fs::copy(&from, &tmp).map_err(|e| format!("copying {}: {e}", from.display()))?;
		if files::sha256(&tmp).ok().as_ref() != Some(&sha256) {
			let _ = fs::remove_file(&tmp);
			return Err(format!("{} changed while being copied", from.display()));
		}
		if to.exists() {
			let _ = fs::remove_file(&tmp);
			return Err(format!("{name} appeared in data/; not overwriting it"));
		}
		fs::rename(&tmp, &to).map_err(|e| format!("{}: {e}", to.display()))?;
		match run_mod {
			RunMod::Installed(_) => println!("  with mod: {name} (installed)"),
			RunMod::File(path) => println!("  with mod: {name} (from {})", path.display()),
		}
	}
	Ok(())
}

/// Removes the recorded copies: only a file in `data/` that still has the recorded
/// content (anything else isn't the run's, and stays).
pub fn remove(paths: &Paths) -> Result<(), String> {
	let mut removed = Vec::new();
	for record in files::read_records(&paths.with_mods_state)? {
		let to = paths.data.join(&record.name);
		let _ = fs::remove_file(paths.data.join(format!("{}{COPY_TMP}", record.name)));
		if !to.exists() {
			continue;
		}
		if files::sha256(&to).is_ok_and(|h| h == record.sha256) {
			fs::remove_file(&to).map_err(|e| format!("{}: {e}", to.display()))?;
			removed.push(record.name);
		} else {
			eprintln!("!! not removing data/{}: it isn't the run's copy (its content differs); left in place", record.name);
		}
	}
	let _ = fs::remove_file(&paths.with_mods_state);
	if !removed.is_empty() {
		println!("  removed the run's mods from data/: {}", removed.join(", "));
	}
	Ok(())
}

/// Removes the loose files an interrupted run of the earlier probe runner placed under
/// the game folder (`--with-loose`), each only while it has its recorded content, then
/// the folders it made, deepest first, while empty.
pub fn remove_loose(paths: &Paths) -> Result<(), String> {
	let Some(state) = files::read_state(&paths.with_loose_state)? else { return Ok(()) };
	let strings = |key: &str| -> Vec<&Value> { state.get(key).and_then(Value::as_array).map(|a| a.iter().collect()).unwrap_or_default() };
	let mut removed = Vec::new();
	for file in strings("files") {
		let (Some(rel), Some(sha256)) = (file.get("rel").and_then(Value::as_str), file.get("sha256").and_then(Value::as_str)) else {
			return Err(format!("{}: not a run's record", paths.with_loose_state.display()));
		};
		let to = paths.game.join(rel);
		let _ = fs::remove_file(to.with_file_name(format!("{}{COPY_TMP}", to.file_name().unwrap_or_default().to_string_lossy())));
		if !to.exists() {
			continue;
		}
		if files::sha256(&to).is_ok_and(|h| h == sha256) {
			fs::remove_file(&to).map_err(|e| format!("{}: {e}", to.display()))?;
			removed.push(rel.to_string());
		} else {
			eprintln!("!! not removing {rel}: it isn't the run's copy (its content differs); left in place");
		}
	}
	let mut dirs: Vec<&str> = strings("dirs").into_iter().filter_map(Value::as_str).collect();
	dirs.sort_by_key(|d| std::cmp::Reverse(d.matches('/').count()));
	for rel in dirs {
		let dir = paths.game.join(rel);
		if fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()) {
			let _ = fs::remove_dir(&dir);
		} else if dir.exists() {
			eprintln!("!! not removing the folder {rel}: not empty");
		}
	}
	let _ = fs::remove_file(&paths.with_loose_state);
	if !removed.is_empty() {
		println!("  removed an earlier run's loose files: {}", removed.join(", "));
	}
	Ok(())
}

/// Puts the harness mod into `data/`.
pub fn place_harness(paths: &Paths, zip: &[u8]) -> Result<(), String> {
	let to = harness_path(paths);
	fs::write(&to, zip).map_err(|e| format!("{}: {e}", to.display()))
}

/// Removes the runners' harness mods from `data/`.
pub fn remove_harness(paths: &Paths) {
	for name in HARNESSES {
		let _ = fs::remove_file(paths.data.join(name));
	}
}

fn harness_path(paths: &Paths) -> PathBuf {
	paths.data.join(bb_test_core::harness::ZIP_NAME)
}

/// Whether Modern Hooks is in `data/` (the harness needs it).
pub fn has_modern_hooks(data: &Path) -> bool {
	fs::read_dir(data).is_ok_and(|d| d.flatten().any(|e| e.file_name().to_string_lossy().starts_with(MODERN_HOOKS)))
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::original::player_files::tests::fake;

	#[test]
	fn a_run_with_an_installed_mod_and_a_file() {
		let (root, paths) = fake("mods");
		for name in ["mod_modern_hooks-0.7.0.zip", "mod_msu 1.9.0.zip", "mod_other.zip"] {
			fs::write(paths.data.join(name), name).unwrap();
		}
		let dev = root.join("mod_dev.zip");
		fs::write(&dev, "dev").unwrap();
		let mods = [paths.data.join("mod_modern_hooks-0.7.0.zip"), paths.data.join("mod_msu 1.9.0.zip"), dev.clone()];
		let run_mods = classify(&paths, &mods).unwrap();
		assert_eq!(run_mods, [RunMod::Installed("mod_msu 1.9.0.zip".into()), RunMod::File(dev.clone())]);
		hold(&paths).unwrap();
		install(&paths, &run_mods).unwrap();
		place_harness(&paths, b"zip").unwrap();
		let names = || {
			let mut n: Vec<String> = fs::read_dir(&paths.data).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
			n.sort();
			n
		};
		assert_eq!(names(), ["data_001.dat", "mod_dev.zip", "mod_modern_hooks-0.7.0.zip", "mod_msu 1.9.0.zip", "mod_zz_bb_test.zip"]);
		// The player replaces the copy of the dev mod meanwhile: it stays.
		fs::write(paths.data.join("mod_dev.zip"), "theirs").unwrap();
		remove_harness(&paths);
		remove(&paths).unwrap();
		restore(&paths).unwrap();
		assert_eq!(names(), ["data_001.dat", "mod_dev.zip", "mod_modern_hooks-0.7.0.zip", "mod_msu 1.9.0.zip", "mod_other.zip"]);
		assert_eq!(fs::read_to_string(paths.data.join("mod_dev.zip")).unwrap(), "theirs");
		assert!(!paths.held_mods.exists() && !paths.with_mods_state.exists());
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn another_modern_hooks_or_a_harness_name_is_refused() {
		let (root, paths) = fake("refused");
		let other = root.join("mod_modern_hooks-9.zip");
		fs::write(&other, "x").unwrap();
		assert!(classify(&paths, &[other]).is_err());
		let harness = root.join("mod_zz_bb_test.zip");
		fs::write(&harness, "x").unwrap();
		assert!(classify(&paths, &[harness]).is_err());
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn the_earlier_runners_loose_files_are_removed() {
		let (root, paths) = fake("loose");
		fs::create_dir_all(paths.data.join("scripts/x")).unwrap();
		fs::write(paths.data.join("scripts/x/a.nut"), "a").unwrap();
		let sha = files::sha256(&paths.data.join("scripts/x/a.nut")).unwrap();
		let state = format!("{{\"files\": [{{\"rel\": \"data/scripts/x/a.nut\", \"sha256\": \"{sha}\"}}], \"dirs\": [\"data/scripts\", \"data/scripts/x\"]}}");
		fs::write(&paths.with_loose_state, state).unwrap();
		remove_loose(&paths).unwrap();
		assert!(!paths.data.join("scripts").exists() && !paths.with_loose_state.exists());
		fs::remove_dir_all(&root).unwrap();
	}
}
