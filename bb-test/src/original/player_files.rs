//! The player's settings and saves around a run of the original: put back exactly as
//! they were, whatever the run (or the mods it loads) did to them.
//!
//! - `config.cfg` is copied once the run has the game and put back byte for byte after
//!   the game is gone.
//! - With mods loaded, the mods run as in normal play (MSU writes its `MSU#*.sav`
//!   storages), so `savegames/` is snapshotted and put back: changed or deleted files
//!   byte for byte, new ones removed (but `bb_probe_*`, the tests' own saves).
//! - With mods loaded, the mods' settings storages are held aside for the run, so every
//!   mod starts at its defaults; each is recorded (name, sha256) before it moves, and only
//!   a file that still matches goes back.
//! - The modern engine's `bb` saves into the same folder by default and holds a lock on
//!   it while it runs: a run takes that lock too, so neither rolls back the other.
//!
//! An interrupted run's leftovers are put back by the next run before it starts, or by
//! `bb-test restore`.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::files::{self, Record};
use super::paths::{Paths, SAVES_STAMP};

/// The prefix of the saves the tests make (and may always delete).
pub const TEST_SAVES: &str = "bb_probe_";
/// MSU's PersistentDataSystem names every storage it writes `MSU#<modID>#<file>.sav`. No
/// other framework writes any; campaign saves never match.
const MOD_SETTINGS_PREFIXES: [&str; 1] = ["MSU#"];
/// An interrupted run's snapshot is put back by the next run only while this fresh, so a
/// recovery can't roll back saves the player made since (`bb-test restore` always does).
const SAVES_RECOVERY_MAX_AGE: Duration = Duration::from_secs(3 * 3600);
/// Files above this are compared by size and time only (`data_001.dat` is 1.3 GB).
const HASH_LIMIT: u64 = 64 << 20;

fn is_mod_settings(name: &str) -> bool {
	MOD_SETTINGS_PREFIXES.iter().any(|p| name.starts_with(p)) && name.to_lowercase().ends_with(".sav")
}

/// Keeps a copy of the player's settings for [`restore_config`]. The copy is made under
/// another name and renamed into place once whole, so a backup that's there is complete;
/// one that fails is dropped (`config.cfg` hasn't changed yet).
pub fn protect_config(paths: &Paths) -> Result<(), String> {
	if !paths.config.exists() {
		return Ok(());
	}
	let partial = &paths.config_backup_partial;
	let kept = files::copy_with_time(&paths.config, partial).and_then(|()| fs::rename(partial, &paths.config_backup));
	kept.map_err(|e| {
		let _ = fs::remove_file(partial);
		format!("{}: {e}", paths.config_backup.display())
	})
}

/// Puts the player's settings back as they were before the run, then drops the copy.
pub fn restore_config(paths: &Paths) -> Result<(), String> {
	let partial = &paths.config_backup_partial;
	if partial.exists() {
		// A copy a run stopped making: never a backup, and config.cfg wasn't changed.
		fs::remove_file(partial).map_err(|e| format!("{}: {e}", partial.display()))?;
	}
	if !paths.config_backup.exists() {
		return Ok(());
	}
	let backup = fs::read(&paths.config_backup).map_err(|e| format!("{}: {e}", paths.config_backup.display()))?;
	if fs::read(&paths.config).ok().as_deref() != Some(backup.as_slice()) {
		files::copy_with_time(&paths.config_backup, &paths.config).map_err(|e| format!("{}: {e}", paths.config.display()))?;
		say!("  restored the player's config.cfg (the run had changed it)");
	}
	fs::remove_file(&paths.config_backup).map_err(|e| format!("{}: {e}", paths.config_backup.display()))
}

/// Snapshots `savegames/` for [`restore_saves`], without the tests' own saves (a restore
/// never brings back one deleted meanwhile). It's taken under another name, stamped and
/// renamed into place once whole, so a snapshot that's there is complete; one that fails
/// is dropped (`savegames/` hasn't changed yet).
pub fn protect_saves(paths: &Paths) -> Result<(), String> {
	let (backup, partial) = (&paths.saves_backup, &paths.saves_backup_partial);
	if backup.exists() {
		return Err(format!("{} is still there: resolve it first (bb-test restore)", backup.display()));
	}
	let err = |e: std::io::Error| format!("{}: {e}", backup.display());
	if partial.exists() {
		fs::remove_dir_all(partial).map_err(err)?;
	}
	let taken = files::copy_tree(&paths.saves, partial, &|name| name.starts_with(TEST_SAVES))
		.and_then(|()| {
			let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
			fs::write(partial.join(SAVES_STAMP), now.to_string())
		})
		.and_then(|()| fs::rename(partial, backup));
	taken.map_err(|e| {
		let _ = fs::remove_dir_all(partial);
		err(e)
	})
}

/// When the snapshot of `savegames/` was taken (seconds since the epoch), or none when
/// it has no stamp: then it's incomplete.
fn snapshot_taken(paths: &Paths) -> Option<f64> {
	fs::read_to_string(&paths.saves_stamp).ok().and_then(|t| t.trim().parse::<f64>().ok())
}

/// Puts `savegames/` back as the snapshot has it, then drops the snapshot. One older
/// than [`SAVES_RECOVERY_MAX_AGE`] (an interrupted run long ago) is left alone unless
/// `force`. One without its stamp is incomplete and is never restored, even with `force`.
pub fn restore_saves(paths: &Paths, force: bool) -> Result<(), String> {
	let (backup, partial) = (&paths.saves_backup, &paths.saves_backup_partial);
	if partial.exists() {
		// A snapshot a run stopped taking: never restored from, and savegames/ wasn't changed.
		fs::remove_dir_all(partial).map_err(|e| format!("{}: {e}", partial.display()))?;
	}
	if !backup.exists() {
		return Ok(());
	}
	let Some(taken) = snapshot_taken(paths) else {
		// Only an older bb-test (or the earlier probe runner) copied straight into it: the
		// copy stopped part-way. It may still hold the only copy of a save, so it stays.
		warn!(
			"!! {} has no {SAVES_STAMP}: a snapshot that stopped part-way, so savegames/ isn't restored from it. Compare it with savegames/, keep what you need and remove it by hand.",
			backup.display()
		);
		return Ok(());
	};
	let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64();
	let age = now - taken;
	if age > SAVES_RECOVERY_MAX_AGE.as_secs_f64() && !force {
		warn!(
			"!! {} is from an interrupted run {:.1} h ago; not restoring it on its own (the player may have saved since). Compare it with savegames/ and resolve it, or run `bb-test restore` to put it back.",
			backup.display(),
			age / 3600.0
		);
		return Ok(());
	}
	let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
	let mut changed = Vec::new();
	for file in files::files_below(backup).map_err(|e| err(backup, e))? {
		if file == paths.saves_stamp {
			continue;
		}
		let rel = file.strip_prefix(backup).expect("below it");
		let current = paths.saves.join(rel);
		let same = fs::read(&current).ok().zip(fs::read(&file).ok()).is_some_and(|(a, b)| a == b);
		if !same {
			if let Some(parent) = current.parent() {
				fs::create_dir_all(parent).map_err(|e| err(parent, e))?;
			}
			files::copy_with_time(&file, &current).map_err(|e| err(&current, e))?;
			changed.push(rel.display().to_string());
		}
	}
	for file in files::files_below(&paths.saves).map_err(|e| err(&paths.saves, e))? {
		let name = file.file_name().unwrap_or_default().to_string_lossy();
		if name.starts_with(TEST_SAVES) {
			continue;
		}
		let rel = file.strip_prefix(&paths.saves).expect("below it");
		if !backup.join(rel).exists() {
			fs::remove_file(&file).map_err(|e| err(&file, e))?;
			changed.push(format!("{} (new, removed)", rel.display()));
		}
	}
	if !changed.is_empty() {
		say!("  restored savegames/ (the run had changed: {})", changed.join(", "));
	}
	fs::remove_dir_all(backup).map_err(|e| err(backup, e))
}

/// Moves the mods' settings storages out of `savegames/`, so every mod starts at its
/// defaults. Each is recorded before it moves (a rename: bytes and time kept).
pub fn hold_mod_settings(paths: &Paths) -> Result<(), String> {
	if paths.held_settings.exists() || paths.held_settings_state.exists() {
		return Err(format!("{} (or its record) is still there: resolve it first (bb-test restore)", paths.held_settings.display()));
	}
	let mut held: Vec<_> = fs::read_dir(&paths.saves)
		.map_err(|e| format!("{}: {e}", paths.saves.display()))?
		.flatten()
		.filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && is_mod_settings(&e.file_name().to_string_lossy()))
		.map(|e| e.path())
		.collect();
	held.sort();
	fs::create_dir(&paths.held_settings).map_err(|e| format!("{}: {e}", paths.held_settings.display()))?;
	let mut records = Vec::new();
	files::write_records(&paths.held_settings_state, &records)?;
	for file in held {
		let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
		records.push(Record { sha256: files::sha256(&file).map_err(|e| format!("{}: {e}", file.display()))?, name: name.clone() });
		files::write_records(&paths.held_settings_state, &records)?;
		fs::rename(&file, paths.held_settings.join(&name)).map_err(|e| format!("{}: {e}", file.display()))?;
	}
	let names: Vec<&str> = records.iter().map(|r| r.name.as_str()).collect();
	say!("  held {} mod-settings file(s) aside (mods start at their defaults){}", names.len(), list(&names));
	Ok(())
}

fn list(names: &[&str]) -> String {
	if names.is_empty() { String::new() } else { format!(": {}", names.join(", ")) }
}

/// Puts the held settings storages back, each only while it matches its record. Runs
/// after [`restore_saves`], which removes the ones the run wrote. A file whose name is
/// taken in `savegames/` by other content stays held, with a warning.
pub fn restore_mod_settings(paths: &Paths) -> Result<(), String> {
	let (held, state) = (&paths.held_settings, &paths.held_settings_state);
	if !held.exists() && !state.exists() {
		return Ok(());
	}
	if paths.saves_backup.exists() && snapshot_taken(paths).is_some() {
		// The snapshot was taken while these were held: restoring it would remove them
		// again as new, so it goes first (a stale one needs `bb-test restore`). An
		// incomplete one is never restored, so it doesn't hold them.
		warn!(
			"!! not restoring the held mod-settings files yet: {} is still there (left in {}; `bb-test restore` puts both back)",
			paths.saves_backup.display(),
			held.display()
		);
		return Ok(());
	}
	let records = files::read_records(state)?;
	let (mut left, mut back) = (Vec::new(), Vec::new());
	for record in &records {
		let (from, to) = (held.join(&record.name), paths.saves.join(&record.name));
		let matches = |p: &Path| p.is_file() && files::sha256(p).is_ok_and(|h| h == record.sha256);
		if !from.is_file() {
			// Interrupted between the record and the move: it never left savegames/.
			if !matches(&to) {
				warn!("!! held mod-settings file {} is neither held nor in savegames/ with its recorded content", record.name);
			}
			continue;
		}
		if !matches(&from) {
			warn!("!! {} differs from its record; left held", from.display());
			left.push(record.clone());
			continue;
		}
		if to.exists() {
			if matches(&to) {
				fs::remove_file(&from).map_err(|e| format!("{}: {e}", from.display()))?;
				continue;
			}
			warn!("!! not restoring {}: savegames/ has another file of that name (left in {})", record.name, held.display());
			left.push(record.clone());
			continue;
		}
		fs::rename(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
		back.push(record.name.as_str());
	}
	let strays: Vec<String> = fs::read_dir(held)
		.map(|entries| {
			entries
				.flatten()
				.map(|e| e.file_name().to_string_lossy().into_owned())
				.filter(|n| !records.iter().any(|r| &r.name == n))
				.collect()
		})
		.unwrap_or_default();
	if !strays.is_empty() {
		warn!("!! {} has files without a record, left alone: {}", held.display(), strays.join(", "));
	}
	if !left.is_empty() || !strays.is_empty() {
		return files::write_records(state, &left);
	}
	if held.exists() {
		fs::remove_dir(held).map_err(|e| format!("{}: {e}", held.display()))?;
	}
	let _ = fs::remove_file(state);
	if !back.is_empty() {
		say!("  restored the player's mod-settings files: {}", back.join(", "));
	}
	Ok(())
}

/// The modern engine's lock on `savegames/`, held for the run: a `bb` playing on these
/// saves stops the run here, and none starts until the run ends.
pub fn lock_saves(paths: &Paths) -> Result<fs::File, String> {
	let folder = fs::File::open(&paths.saves).map_err(|e| format!("{}: {e}", paths.saves.display()))?;
	match folder.try_lock() {
		Ok(()) => Ok(folder),
		Err(fs::TryLockError::WouldBlock) => Err(format!(
			"the modern engine (bb) is running with its saves in {}; runs of the original wait until it's closed (they'd race its saves)",
			paths.saves.display()
		)),
		Err(fs::TryLockError::Error(e)) => Err(format!("{}: {e}", paths.saves.display())),
	}
}

/// What a run must leave as it found it: every file in `data/`, `savegames/` (but the
/// tests' saves) and `config.cfg`, as (size, modification time, sha256 up to
/// [`HASH_LIMIT`]). Taken while holding the queue.
pub type Untouched = BTreeMap<String, (u64, Option<SystemTime>, Option<String>)>;

pub fn untouched(paths: &Paths) -> Result<Untouched, String> {
	let mut state = Untouched::new();
	let err = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
	for (root, base) in [(&paths.data, &paths.game), (&paths.saves, &paths.documents)] {
		for file in files::files_below(root).map_err(|e| err(root, e))? {
			if root == &paths.saves && file.file_name().is_some_and(|n| n.to_string_lossy().starts_with(TEST_SAVES)) {
				continue;
			}
			let meta = fs::metadata(&file).map_err(|e| err(&file, e))?;
			let hash = if meta.len() <= HASH_LIMIT { Some(files::sha256(&file).map_err(|e| err(&file, e))?) } else { None };
			let rel = file.strip_prefix(base).expect("below it").display().to_string();
			state.insert(rel, (meta.len(), meta.modified().ok(), hash));
		}
	}
	if paths.config.exists() {
		let meta = fs::metadata(&paths.config).map_err(|e| err(&paths.config, e))?;
		state.insert("config.cfg".to_string(), (meta.len(), None, Some(files::sha256(&paths.config).map_err(|e| err(&paths.config, e))?)));
	}
	Ok(state)
}

/// What differs from `before`, as problems; none when the run left everything as it was.
pub fn check_untouched(paths: &Paths, before: &Untouched) -> Vec<String> {
	let after = match untouched(paths) {
		Ok(after) => after,
		Err(e) => return vec![format!("couldn't check data/, savegames/ and config.cfg after the run: {e}")],
	};
	let diff: Vec<String> = before
		.keys()
		.chain(after.keys().filter(|k| !before.contains_key(*k)))
		.filter(|k| before.get(*k) != after.get(*k))
		.map(|k| {
			let how = if !after.contains_key(k) {
				"removed"
			} else if !before.contains_key(k) {
				"new"
			} else {
				"changed"
			};
			format!("{k} ({how})")
		})
		.collect();
	if diff.is_empty() {
		say!("  checked: data/, savegames/ and config.cfg are as before the run ({} files)", after.len());
		Vec::new()
	} else {
		vec![format!("the player's files aren't as before the run: {}", diff.join(", "))]
	}
}

#[cfg(test)]
pub(super) mod tests {
	use super::*;
	use std::path::PathBuf;

	/// A fake Steam install with a Proton prefix, for one test.
	pub fn fake(name: &str) -> (PathBuf, Paths) {
		let root = std::env::temp_dir().join(format!("bb-test-player-{name}-{}", std::process::id()));
		let _ = fs::remove_dir_all(&root);
		let library = root.join("steamapps");
		let data = library.join("common/Battle Brothers/data");
		fs::create_dir_all(&data).unwrap();
		fs::write(data.join("data_001.dat"), "dat").unwrap();
		fs::create_dir_all(library.join("compatdata/365360/pfx")).unwrap();
		let paths = Paths::new(&data, &root).unwrap();
		fs::create_dir_all(&paths.saves).unwrap();
		fs::write(&paths.config, [0u8, 1, 2]).unwrap();
		(root, paths)
	}

	#[test]
	fn config_and_saves_come_back() {
		let (root, paths) = fake("saves");
		fs::write(paths.saves.join("campaign.sav"), "mine").unwrap();
		fs::write(paths.saves.join("MSU#mod_msu#ModSettings.sav"), "settings").unwrap();
		let before = untouched(&paths).unwrap();
		protect_config(&paths).unwrap();
		hold_mod_settings(&paths).unwrap();
		assert!(!paths.saves.join("MSU#mod_msu#ModSettings.sav").exists());
		protect_saves(&paths).unwrap();
		// The run: settings changed, a save overwritten, MSU writes its storage, a test save.
		fs::write(&paths.config, [9u8]).unwrap();
		fs::write(paths.saves.join("campaign.sav"), "overwritten").unwrap();
		fs::write(paths.saves.join("MSU#mod_msu#ModSettings.sav"), "defaults").unwrap();
		fs::write(paths.saves.join("bb_probe_x.sav"), "test").unwrap();
		restore_config(&paths).unwrap();
		restore_saves(&paths, true).unwrap();
		restore_mod_settings(&paths).unwrap();
		assert_eq!(check_untouched(&paths, &before), Vec::<String>::new());
		assert!(!paths.held_settings.exists() && !paths.held_settings_state.exists() && !paths.saves_backup.exists());
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_stale_snapshot_waits_for_restore() {
		let (root, paths) = fake("stale");
		fs::write(paths.saves.join("a.sav"), "a").unwrap();
		protect_saves(&paths).unwrap();
		fs::write(&paths.saves_stamp, "0").unwrap();
		fs::write(paths.saves.join("a.sav"), "newer").unwrap();
		restore_saves(&paths, false).unwrap();
		assert_eq!(fs::read_to_string(paths.saves.join("a.sav")).unwrap(), "newer");
		restore_saves(&paths, true).unwrap();
		assert_eq!(fs::read_to_string(paths.saves.join("a.sav")).unwrap(), "a");
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_snapshot_that_fails_part_way_changes_nothing() {
		let (root, paths) = fake("failed-snapshot");
		for i in 0..20 {
			fs::write(paths.saves.join(format!("campaign{i}.sav")), "mine").unwrap();
		}
		// A file the copy can't read, part-way through (a link to nothing fails as root too).
		std::os::unix::fs::symlink(root.join("gone"), paths.saves.join("campaign10b.sav")).unwrap();
		assert!(protect_saves(&paths).is_err());
		assert!(!paths.saves_backup.exists() && !paths.saves_backup_partial.exists());
		// What a launch's cleanup does next.
		restore_saves(&paths, true).unwrap();
		assert_eq!(fs::read_dir(&paths.saves).unwrap().count(), 21);
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_snapshot_stopped_part_way_is_never_restored() {
		let (root, paths) = fake("partial-snapshot");
		fs::write(paths.saves.join("a.sav"), "a").unwrap();
		fs::write(paths.saves.join("b.sav"), "b").unwrap();
		// A run killed while taking it: what this version leaves...
		fs::create_dir_all(&paths.saves_backup_partial).unwrap();
		fs::write(paths.saves_backup_partial.join("a.sav"), "").unwrap();
		restore_saves(&paths, true).unwrap();
		assert!(!paths.saves_backup_partial.exists());
		// ...and what an older one left: no stamp. It's kept, savegames/ left as it is.
		fs::create_dir_all(&paths.saves_backup).unwrap();
		fs::write(paths.saves_backup.join("a.sav"), "").unwrap();
		fs::write(paths.saves.join("MSU#a.sav"), "settings").unwrap();
		hold_mod_settings(&paths).unwrap();
		restore_saves(&paths, true).unwrap();
		restore_mod_settings(&paths).unwrap();
		assert!(paths.saves_backup.join("a.sav").exists());
		for (name, content) in [("a.sav", "a"), ("b.sav", "b"), ("MSU#a.sav", "settings")] {
			assert_eq!(fs::read_to_string(paths.saves.join(name)).unwrap(), content);
		}
		assert!(protect_saves(&paths).is_err(), "a run with mods waits until it's resolved");
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_config_backup_that_fails_changes_nothing() {
		let (root, paths) = fake("failed-config");
		// The copy can't be made (its name is taken by a folder).
		fs::create_dir_all(&paths.config_backup_partial).unwrap();
		assert!(protect_config(&paths).is_err());
		assert!(!paths.config_backup.exists());
		fs::remove_dir_all(&paths.config_backup_partial).unwrap();
		restore_config(&paths).unwrap();
		assert_eq!(fs::read(&paths.config).unwrap(), [0u8, 1, 2]);
		// A run killed while making it leaves a part of a copy: dropped, never copied back.
		fs::write(&paths.config_backup_partial, [0u8]).unwrap();
		restore_config(&paths).unwrap();
		assert!(!paths.config_backup_partial.exists());
		assert_eq!(fs::read(&paths.config).unwrap(), [0u8, 1, 2]);
		// And one that works is complete.
		protect_config(&paths).unwrap();
		assert_eq!(fs::read(&paths.config_backup).unwrap(), [0u8, 1, 2]);
		assert!(!paths.config_backup_partial.exists());
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_held_setting_that_changed_stays_held() {
		let (root, paths) = fake("tampered");
		fs::write(paths.saves.join("MSU#a.sav"), "a").unwrap();
		hold_mod_settings(&paths).unwrap();
		fs::write(paths.held_settings.join("MSU#a.sav"), "tampered").unwrap();
		restore_mod_settings(&paths).unwrap();
		assert!(paths.held_settings.join("MSU#a.sav").exists() && !paths.saves.join("MSU#a.sav").exists());
		assert_eq!(files::read_records(&paths.held_settings_state).unwrap().len(), 1);
		fs::remove_dir_all(&root).unwrap();
	}

	#[test]
	fn a_change_is_reported() {
		let (root, paths) = fake("changed");
		let before = untouched(&paths).unwrap();
		fs::write(paths.data.join("mod_new.zip"), "x").unwrap();
		let problems = check_untouched(&paths, &before);
		assert_eq!(problems.len(), 1);
		assert!(problems[0].contains("data/mod_new.zip (new)"), "{problems:?}");
		fs::remove_dir_all(&root).unwrap();
	}
}
