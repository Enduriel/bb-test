//! The harness mod a run mounts: the fixed files in `harness/` plus that run's
//! configuration and tests.

use crate::test_file::Mode;

/// The harness's name, without `.zip`: it sorts after every mod, so it loads last.
pub const MOD_NAME: &str = "mod_zz_bb_test";
/// Its file name.
pub const ZIP_NAME: &str = "mod_zz_bb_test.zip";

const PRELOAD: &str = include_str!("../../harness/scripts/!mods_preload/mod_bb_test.nut");
const HARNESS_JS: &str = include_str!("../../harness/ui/mods/bb_test/harness.js");
const SNAPSHOT_JS: &str = include_str!("../../harness/ui/mods/bb_test/snapshot.js");

/// What one launch runs.
pub struct HarnessRun<'a> {
	pub mode: &'a Mode,
	/// The mods the tests need, by Modern Hooks id.
	pub mods: &'a [String],
	/// The tests' combined source.
	pub tests: Option<&'a str>,
	pub setup: Option<&'a str>,
	pub preload: Option<&'a str>,
	/// The UI part.
	pub js: Option<&'a str>,
	/// The port of the runner's server for the UI part's sends; 0 for none (they go
	/// through the log).
	pub port: u16,
}

impl HarnessRun<'_> {
	/// The harness mod's zip.
	pub fn zip(&self) -> Vec<u8> {
		let mut files = vec![
			("scripts/!mods_preload/mod_bb_test.nut".to_string(), PRELOAD.as_bytes().to_vec()),
			("bb_test/config.nut".to_string(), self.config().into_bytes()),
		];
		for (name, source) in [("tests", self.tests), ("setup", self.setup), ("preload", self.preload)] {
			if let Some(source) = source {
				files.push((format!("bb_test/{name}.nut"), source.as_bytes().to_vec()));
			}
		}
		if let Some(js) = self.js {
			for (name, text) in [
				("harness.js", HARNESS_JS.to_string()),
				("snapshot.js", SNAPSHOT_JS.to_string()),
				("config.js", format!("var BbTestConfig = {{ port: {} }};\n", self.port)),
				("tests.js", js.to_string()),
			] {
				files.push((format!("ui/mods/bb_test/{name}"), text.into_bytes()));
			}
		}
		crate::zip::stored(&files)
	}

	/// `bb_test/config.nut`: sets the harness's settings for this launch.
	fn config(&self) -> String {
		let (mode, seed) = match self.mode {
			Mode::Menu => ("menu", crate::test_file::DEFAULT_SEED),
			Mode::Campaign(seed) => ("campaign", seed.as_str()),
		};
		let mods: Vec<String> = self.mods.iter().map(|m| squirrel_string(m)).collect();
		format!(
			"::BbTest.Mode = {};\n::BbTest.Seed = {};\n::BbTest.Mods = [{}];\n::BbTest.HasTests = {};\n::BbTest.HasSetup = {};\n::BbTest.HasPreload = {};\n::BbTest.HasJS = {};\n",
			squirrel_string(mode),
			squirrel_string(seed),
			mods.join(", "),
			self.tests.is_some(),
			self.setup.is_some(),
			self.preload.is_some(),
			self.js.is_some(),
		)
	}
}

/// `s` as a Squirrel string literal.
pub(crate) fn squirrel_string(s: &str) -> String {
	let mut out = String::from("\"");
	for c in s.chars() {
		match c {
			'"' => out.push_str("\\\""),
			'\\' => out.push_str("\\\\"),
			'\n' => out.push_str("\\n"),
			c => out.push(c),
		}
	}
	out.push('"');
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn config() {
		let mode = Mode::Campaign("a\"b".to_string());
		let mods = ["mod_msu".to_string()];
		let run = HarnessRun { mode: &mode, mods: &mods, tests: Some("x"), setup: None, preload: None, js: None, port: 0 };
		assert_eq!(
			run.config(),
			"::BbTest.Mode = \"campaign\";\n::BbTest.Seed = \"a\\\"b\";\n::BbTest.Mods = [\"mod_msu\"];\n::BbTest.HasTests = true;\n::BbTest.HasSetup = false;\n::BbTest.HasPreload = false;\n::BbTest.HasJS = false;\n"
		);
	}

	#[test]
	fn files() {
		let run = |tests, js| HarnessRun { mode: &Mode::Menu, mods: &[], tests, setup: None, preload: None, js, port: 7 }.zip();
		let (with, without) = (run(Some("x"), Some("y")), run(None, None));
		let count = |zip: &[u8], name: &str| zip.windows(name.len()).filter(|w| *w == name.as_bytes()).count();
		// Each file's name is in its local header and in the central directory (the
		// preload's comments name some too).
		for name in ["bb_test/tests.nut", "ui/mods/bb_test/tests.js", "ui/mods/bb_test/config.js"] {
			assert_eq!(count(&with, name), count(&without, name) + 2, "{name}");
		}
		assert_eq!(count(&with, "bb_test/setup.nut"), count(&without, "bb_test/setup.nut"));
	}
}
