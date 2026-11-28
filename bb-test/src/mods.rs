//! The mods a run loads: `--mod` values resolved to zips, plus Modern Hooks, which the
//! harness needs. A mod named by name is an installed one, wherever a run of the
//! original has it for the moment (`bb_test_core::mods_aside`).

use std::path::{Path, PathBuf};

const MODERN_HOOKS: &str = "mod_modern_hooks";

/// `specs` as zips: each an existing file's path, or a zip in `data` named exactly or by
/// a unique prefix. Modern Hooks (the newest in `data`) is added unless one of them is it.
pub fn resolve(specs: &[String], data: Option<&Path>) -> Result<Vec<PathBuf>, String> {
	let installed = || -> Result<Vec<PathBuf>, String> {
		let data = data.ok_or("a mod named by name needs --data, the folder it's in")?;
		// The installed ones, also while a run of the original holds them aside.
		let mut zips = bb_test_core::mods_aside::user_mods(data).map_err(|e| format!("{}: {e}", data.display()))?;
		zips.sort_by(|a, b| file_name(a).cmp(file_name(b)));
		Ok(zips)
	};
	let mut mods = Vec::new();
	for spec in specs {
		let path = Path::new(spec);
		if path.is_file() {
			mods.push(path.to_path_buf());
			continue;
		}
		let zips = installed()?;
		let exact: Vec<&PathBuf> = zips.iter().filter(|p| file_name(p) == *spec).collect();
		let matches = if exact.is_empty() { zips.iter().filter(|p| file_name(p).starts_with(spec.as_str())).collect() } else { exact };
		match matches[..] {
			[one] => mods.push(one.clone()),
			_ => {
				let names: Vec<&str> = matches.iter().map(|p| file_name(p)).collect();
				return Err(format!("--mod {spec}: no file, and {} mods in the data folder match ({})", matches.len(), names.join(", ")));
			}
		}
	}
	if !mods.iter().any(|m| file_name(m).starts_with(MODERN_HOOKS)) {
		let hooks = data
			.and_then(|_| installed().ok())
			.and_then(|zips| {
				zips.into_iter().filter(|p| file_name(p).starts_with(MODERN_HOOKS)).max_by(|a, b| {
					let key = |p: &PathBuf| (version(file_name(p)), file_name(p).to_string());
					key(a).cmp(&key(b))
				})
			})
			.ok_or("the harness needs Modern Hooks: name its zip with --mod, or the data folder it's in with --data")?;
		mods.insert(0, hooks);
	}
	Ok(mods)
}

/// The version in a Modern Hooks zip's name (`mod_modern_hooks-0.10.0.zip`), for picking
/// the newest: its numbers, compared as numbers, and whether it's a release (no suffix
/// such as `-rc1`, which comes before the release). A name without one sorts first.
fn version(name: &str) -> (Vec<u64>, bool) {
	let rest = name.strip_prefix(MODERN_HOOKS).unwrap_or(name);
	let rest = rest.strip_suffix(".zip").unwrap_or(rest).trim_start_matches(['-', '_', 'v']);
	let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
	let numbers = rest[..end].split('.').map_while(|n| n.parse().ok()).collect();
	(numbers, end == rest.len())
}

fn file_name(path: &Path) -> &str {
	path.file_name().and_then(|n| n.to_str()).unwrap_or("")
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn names_and_paths() {
		let dir = std::env::temp_dir().join(format!("bb-test-mods-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(&dir).unwrap();
		for name in ["mod_modern_hooks-0.6.0.zip", "mod_modern_hooks-0.7.0.zip", "mod_msu-1.9.0.zip", "mod_msx.zip", "data_001.dat"] {
			std::fs::write(dir.join(name), b"").unwrap();
		}
		let names = |mods: Vec<PathBuf>| mods.iter().map(|m| file_name(m).to_string()).collect::<Vec<_>>();
		let mods = resolve(&["mod_msu".to_string()], Some(&dir)).unwrap();
		assert_eq!(names(mods), ["mod_modern_hooks-0.7.0.zip", "mod_msu-1.9.0.zip"]);
		// A prefix two mods share, and no data folder for a name.
		assert!(resolve(&["mod_ms".to_string()], Some(&dir)).unwrap_err().contains("2 mods"));
		assert!(resolve(&["mod_msu".to_string()], None).is_err());
		// A path, with Modern Hooks named too.
		let path = dir.join("mod_msx.zip").to_string_lossy().into_owned();
		let hooks = dir.join("mod_modern_hooks-0.6.0.zip").to_string_lossy().into_owned();
		assert_eq!(names(resolve(&[hooks, path], None).unwrap()), ["mod_modern_hooks-0.6.0.zip", "mod_msx.zip"]);
		let _ = std::fs::remove_dir_all(&dir);
	}

	#[test]
	fn newest_modern_hooks() {
		let dir = std::env::temp_dir().join(format!("bb-test-mods-hooks-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(&dir).unwrap();
		for name in ["mod_modern_hooks-0.9.0.zip", "mod_modern_hooks-0.10.0.zip", "mod_modern_hooks-0.10.0-rc1.zip"] {
			std::fs::write(dir.join(name), b"").unwrap();
		}
		let mods = resolve(&[], Some(&dir)).unwrap();
		assert_eq!(mods.iter().map(|m| file_name(m)).collect::<Vec<_>>(), ["mod_modern_hooks-0.10.0.zip"]);
		let _ = std::fs::remove_dir_all(&dir);
	}
}
