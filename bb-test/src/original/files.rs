//! File helpers for the player's files: hashes, copies that keep a file's modification
//! time (as the player's file had it), and the runs' records, written whole or not at all.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use bb_test_core::json::{self, Value};

pub fn sha256(path: &Path) -> io::Result<String> {
	bb_test_core::sha256::file_hex(path)
}

/// Copies `from` to `to` with its modification time.
pub fn copy_with_time(from: &Path, to: &Path) -> io::Result<()> {
	fs::copy(from, to)?;
	let modified = fs::metadata(from)?.modified()?;
	fs::File::options().write(true).open(to)?.set_modified(modified)
}

/// Copies the folder `from` to `to` (which must not exist), files with their times,
/// leaving out the top-level entries `skip` says to.
pub fn copy_tree(from: &Path, to: &Path, skip: &dyn Fn(&str) -> bool) -> io::Result<()> {
	fs::create_dir_all(to)?;
	for entry in fs::read_dir(from)? {
		let entry = entry?;
		let name = entry.file_name();
		if skip(&name.to_string_lossy()) {
			continue;
		}
		let (path, dest) = (entry.path(), to.join(&name));
		if entry.file_type()?.is_dir() {
			copy_tree(&path, &dest, &|_| false)?;
		} else {
			copy_with_time(&path, &dest)?;
		}
	}
	Ok(())
}

/// Every file below `dir`, sorted (folders followed, links not).
pub fn files_below(dir: &Path) -> io::Result<Vec<PathBuf>> {
	let mut out = Vec::new();
	let mut stack = vec![dir.to_path_buf()];
	while let Some(at) = stack.pop() {
		for entry in fs::read_dir(&at)? {
			let entry = entry?;
			let kind = entry.file_type()?;
			if kind.is_dir() {
				stack.push(entry.path());
			} else if kind.is_file() {
				out.push(entry.path());
			}
		}
	}
	out.sort();
	Ok(out)
}

/// The record file at `path`, or none when there's none.
pub fn read_state(path: &Path) -> Result<Option<Value>, String> {
	match fs::read_to_string(path) {
		Ok(text) => json::parse(&text).map(Some).ok_or_else(|| format!("{}: not a run's record", path.display())),
		Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
		Err(e) => Err(format!("{}: {e}", path.display())),
	}
}

/// Writes the record file at `path` whole (a new file renamed over it).
pub fn write_state(path: &Path, value: &Value) -> Result<(), String> {
	let tmp = path.with_file_name(format!("{}.tmp", path.file_name().unwrap_or_default().to_string_lossy()));
	fs::write(&tmp, value.to_text()).and_then(|()| fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// `{name, sha256}` records (the held mod settings, the copied mods).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
	pub name: String,
	pub sha256: String,
}

pub fn read_records(path: &Path) -> Result<Vec<Record>, String> {
	let Some(value) = read_state(path)? else { return Ok(Vec::new()) };
	let records = value.as_array().and_then(|items| {
		items
			.iter()
			.map(|r| Some(Record { name: r.get("name")?.as_str()?.to_string(), sha256: r.get("sha256")?.as_str()?.to_string() }))
			.collect::<Option<Vec<_>>>()
	});
	records.ok_or_else(|| format!("{}: not a list of {{name, sha256}}", path.display()))
}

pub fn write_records(path: &Path, records: &[Record]) -> Result<(), String> {
	let value = Value::Array(records.iter().map(|r| json::record(&[("name", &r.name), ("sha256", &r.sha256)])).collect());
	write_state(path, &value)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn records_round_trip_and_copies_keep_their_time() {
		let dir = std::env::temp_dir().join(format!("bb-test-files-{}", std::process::id()));
		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(dir.join("a/b")).unwrap();
		let state = dir.join("state.json");
		assert_eq!(read_records(&state).unwrap(), []);
		let records = [Record { name: "mod \"x\".zip".into(), sha256: "00".into() }];
		write_records(&state, &records).unwrap();
		assert_eq!(read_records(&state).unwrap(), records);

		let file = dir.join("a/b/f.sav");
		fs::write(&file, "x").unwrap();
		let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
		fs::File::options().write(true).open(&file).unwrap().set_modified(old).unwrap();
		fs::write(dir.join("a/skip.sav"), "y").unwrap();
		copy_tree(&dir.join("a"), &dir.join("copy"), &|n| n == "skip.sav").unwrap();
		assert_eq!(fs::metadata(dir.join("copy/b/f.sav")).unwrap().modified().unwrap(), old);
		assert!(!dir.join("copy/skip.sav").exists());
		assert_eq!(files_below(&dir.join("a")).unwrap(), [dir.join("a/b/f.sav"), dir.join("a/skip.sav")]);
		fs::remove_dir_all(&dir).unwrap();
	}
}
