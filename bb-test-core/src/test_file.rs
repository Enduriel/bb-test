//! Test files and their header lines (docs/format.md, "Test files").
//!
//! A test is a `.nut` file with a `// mode:` line. Files beside it with the same stem
//! belong to it: `<stem>.js` (its UI part), `<stem>.setup.nut`, `<stem>.preload.nut` and
//! `<stem>.expected.txt`.

use std::fmt;
use std::path::{Path, PathBuf};

/// The seed of a campaign test without `seed=`: the earlier probe runner's default.
pub const DEFAULT_SEED: &str = "probe";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
	/// At the main menu.
	Menu,
	/// After a new campaign with this seed has started.
	Campaign(String),
}

impl fmt::Display for Mode {
	fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
		match self {
			Mode::Menu => write!(f, "menu"),
			Mode::Campaign(seed) => write!(f, "campaign seed={seed}"),
		}
	}
}

/// How a test's lines are compared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
	/// Every line must match, and neither side may have extra lines.
	Exact,
	/// Every expected line must match; extra lines are fine (a coverage check).
	Subset,
}

#[derive(Clone, Debug)]
pub struct TestFile {
	/// The path below the folder it was found in, without `.nut`, with `/` (`menu/math`).
	pub name: String,
	pub path: PathBuf,
	pub source: String,
	pub mode: Mode,
	/// The Modern Hooks ids of the mods it needs (`// mods:`).
	pub mods: Vec<String>,
	pub compare: Compare,
	/// Seconds the run may take (`// timeout:`), else the runner's default for the mode.
	pub timeout: Option<u64>,
	pub js: Option<PathBuf>,
	pub setup: Option<PathBuf>,
	pub preload: Option<PathBuf>,
	pub expected: Option<PathBuf>,
}

impl TestFile {
	/// Reads the test at `path`, named `name`: none if it has no `// mode:` line (a file
	/// the tests share, not a test).
	pub fn read(path: &Path, name: String) -> Result<Option<TestFile>, String> {
		let source = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
		if !source.lines().any(|l| l.starts_with("// mode:")) {
			return Ok(None);
		}
		let headers = Headers::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
		let mode = headers.mode.expect("a `// mode:` line parses to a mode or fails");
		let beside = |suffix: &str| {
			let stem = path.file_stem()?.to_str()?;
			let file = path.with_file_name(format!("{stem}{suffix}"));
			file.is_file().then_some(file)
		};
		Ok(Some(TestFile {
			name,
			path: path.to_path_buf(),
			mode,
			mods: headers.mods,
			compare: headers.compare,
			timeout: headers.timeout,
			js: beside(".js"),
			setup: beside(".setup.nut"),
			preload: beside(".preload.nut"),
			expected: beside(".expected.txt"),
			source,
		}))
	}

	/// Whether it can't share a launch with other tests: it has a UI part, setup or
	/// preload files, or may end the run itself later (`DeferDone`).
	pub fn runs_alone(&self) -> bool {
		self.js.is_some() || self.setup.is_some() || self.preload.is_some() || self.source.contains("DeferDone")
	}
}

/// The header lines of a test's source.
#[derive(Debug, PartialEq)]
struct Headers {
	mode: Option<Mode>,
	mods: Vec<String>,
	compare: Compare,
	timeout: Option<u64>,
}

impl Headers {
	fn parse(source: &str) -> Result<Headers, String> {
		let mut headers = Headers { mode: None, mods: Vec::new(), compare: Compare::Exact, timeout: None };
		for line in source.lines() {
			let Some(line) = line.strip_prefix("// ") else { continue };
			if let Some(value) = line.strip_prefix("mode:") {
				if headers.mode.is_some() {
					return Err("two `// mode:` lines".to_string());
				}
				headers.mode = Some(parse_mode(value.trim())?);
			} else if let Some(value) = line.strip_prefix("mods:") {
				headers.mods.extend(value.split(',').map(str::trim).filter(|m| !m.is_empty()).map(String::from));
			} else if let Some(value) = line.strip_prefix("compare:") {
				headers.compare = match value.trim() {
					"exact" => Compare::Exact,
					"subset" => Compare::Subset,
					other => return Err(format!("`// compare: {other}`: exact or subset")),
				};
			} else if let Some(value) = line.strip_prefix("timeout:") {
				let value = value.trim();
				headers.timeout = Some(value.parse().map_err(|_| format!("`// timeout: {value}`: seconds"))?);
			}
		}
		Ok(headers)
	}
}

fn parse_mode(value: &str) -> Result<Mode, String> {
	let mut words = value.split_whitespace();
	let mode = match (words.next(), words.next(), words.next()) {
		(Some("menu"), None, _) => Mode::Menu,
		(Some("campaign"), None, _) => Mode::Campaign(DEFAULT_SEED.to_string()),
		(Some("campaign"), Some(seed), None) => match seed.strip_prefix("seed=") {
			Some(seed) if !seed.is_empty() => Mode::Campaign(seed.to_string()),
			_ => return Err(format!("`// mode: {value}`: campaign seed=S")),
		},
		_ => return Err(format!("`// mode: {value}`: menu, or campaign [seed=S]")),
	};
	Ok(mode)
}

/// Whether `path` is a test's companion file rather than a test.
fn is_companion(path: &Path) -> bool {
	let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
	name.ends_with(".setup.nut") || name.ends_with(".preload.nut")
}

/// The tests at `paths`: each a test file (named by its stem) or a folder, searched
/// recursively (each named by its path below the folder; its `.nut`s without a `// mode:`
/// line aren't tests). In name order per argument.
pub fn find(paths: &[PathBuf]) -> Result<Vec<TestFile>, String> {
	let mut tests = Vec::new();
	for path in paths {
		if path.is_dir() {
			let mut files = Vec::new();
			collect(path, &mut files).map_err(|e| format!("{}: {e}", path.display()))?;
			files.sort();
			for file in files {
				let name = file.strip_prefix(path).unwrap_or(&file).with_extension("");
				let name = name.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
				tests.extend(TestFile::read(&file, name)?);
			}
		} else {
			let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
			let test = TestFile::read(path, name)?.ok_or_else(|| {
				format!("{}: not a test: no `// mode: menu` or `// mode: campaign [seed=S]` line", path.display())
			})?;
			tests.push(test);
		}
	}
	Ok(tests)
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
	for entry in std::fs::read_dir(dir)? {
		let path = entry?.path();
		if path.is_dir() {
			collect(&path, out)?;
		} else if path.extension().is_some_and(|e| e == "nut") && !is_companion(&path) {
			out.push(path);
		}
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn headers() {
		let source = "// mode: campaign seed=abc\n// mods: mod_msu, mod_swifter\n// mods: mod_x\n// compare: subset\n// timeout: 90\nlocal x = 1;\n";
		assert_eq!(
			Headers::parse(source),
			Ok(Headers {
				mode: Some(Mode::Campaign("abc".to_string())),
				mods: vec!["mod_msu".to_string(), "mod_swifter".to_string(), "mod_x".to_string()],
				compare: Compare::Subset,
				timeout: Some(90),
			})
		);
	}

	#[test]
	fn modes() {
		assert_eq!(parse_mode("menu"), Ok(Mode::Menu));
		assert_eq!(parse_mode("campaign"), Ok(Mode::Campaign(DEFAULT_SEED.to_string())));
		assert_eq!(parse_mode("campaign seed=x"), Ok(Mode::Campaign("x".to_string())));
		assert!(parse_mode("campaign x").is_err());
		assert!(parse_mode("campaign seed=").is_err());
		assert!(parse_mode("menu seed=x").is_err());
		assert!(parse_mode("battle").is_err());
	}

	#[test]
	fn errors() {
		assert!(Headers::parse("// mode: menu\n// mode: menu\n").is_err());
		assert!(Headers::parse("// compare: some\n").is_err());
		assert!(Headers::parse("// timeout: soon\n").is_err());
		// Other comments, and headers not at a line's start, are ignored.
		assert_eq!(Headers::parse("// Mode: campaign.\n  // mode: x\n").map(|h| h.mode), Ok(None));
	}

	#[test]
	fn helpers_in_a_folder_are_not_tests() {
		let dir = std::env::temp_dir().join(format!("bb-test-find-{}", std::process::id()));
		let _ = std::fs::remove_dir_all(&dir);
		std::fs::create_dir_all(dir.join("menu")).unwrap();
		std::fs::write(dir.join("menu/a.nut"), "// mode: menu\n").unwrap();
		std::fs::write(dir.join("menu/helpers.nut"), "::helper <- 1;\n").unwrap();
		let tests = find(std::slice::from_ref(&dir)).unwrap();
		assert_eq!(tests.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["menu/a"]);
		// Named directly, it's an error: it was meant as a test.
		assert!(find(&[dir.join("menu/helpers.nut")]).unwrap_err().contains("not a test"));
		let _ = std::fs::remove_dir_all(&dir);
	}
}
