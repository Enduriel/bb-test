//! Tests grouped into launches: the tests of one mode (and seed) share a game launch,
//! each wrapped in its own function and `try` behind a `PROBE_SECTION <name>` line, so
//! one failing test can't hide the others.

use crate::harness::squirrel_string;
use crate::test_file::{Mode, TestFile};

/// The tests one launch runs.
pub struct Group<'a> {
	pub mode: Mode,
	pub tests: Vec<&'a TestFile>,
}

impl Group<'_> {
	/// The script the harness runs: every test in turn. The same text the parity suite's
	/// runners build, so their recorded outputs stay comparable.
	pub fn source(&self) -> String {
		let mut out = String::new();
		for test in &self.tests {
			out.push_str(&format!("::logInfo({});\n", squirrel_string(&format!("PROBE_SECTION {}", test.name))));
			out.push_str("try { (function() {\n");
			out.push_str(&test.source);
			out.push_str("\n}).call(::getroottable()); } catch (e) { ::logInfo(\"PROBE_SECTION_FAIL \" + e); }\n");
		}
		out
	}

	/// The `// mods:` of every test in it.
	pub fn mods(&self) -> Vec<String> {
		let mut mods: Vec<String> = self.tests.iter().flat_map(|t| t.mods.iter().cloned()).collect();
		mods.sort();
		mods.dedup();
		mods
	}

	/// The one test that runs alone, if this group is one.
	pub fn alone(&self) -> Option<&TestFile> {
		match self.tests[..] {
			[test] if test.runs_alone() => Some(test),
			_ => None,
		}
	}
}

/// `tests` in launches: one per mode for the tests that can share one, in the order of
/// their first test, and one for each test that runs alone.
pub fn groups(tests: &[TestFile]) -> Vec<Group<'_>> {
	let mut groups: Vec<Group> = Vec::new();
	for test in tests {
		if test.runs_alone() {
			groups.push(Group { mode: test.mode.clone(), tests: vec![test] });
			continue;
		}
		match groups.iter_mut().find(|g| g.mode == test.mode && g.alone().is_none()) {
			Some(group) => group.tests.push(test),
			None => groups.push(Group { mode: test.mode.clone(), tests: vec![test] }),
		}
	}
	groups
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::test_file::Compare;
	use std::path::PathBuf;

	fn test(name: &str, mode: Mode, source: &str) -> TestFile {
		TestFile {
			name: name.to_string(),
			path: PathBuf::from(name),
			source: source.to_string(),
			mode,
			mods: vec![format!("mod_{name}")],
			compare: Compare::Exact,
			timeout: None,
			js: None,
			setup: None,
			preload: None,
			expected: None,
		}
	}

	#[test]
	fn grouping() {
		let campaign = Mode::Campaign("s".to_string());
		let tests = [
			test("a", Mode::Menu, "x"),
			test("b", campaign.clone(), "y"),
			test("c", Mode::Menu, "::BbTest.DeferDone = true;"),
			test("d", Mode::Menu, "z"),
		];
		let groups = groups(&tests);
		let names: Vec<Vec<&str>> = groups.iter().map(|g| g.tests.iter().map(|t| t.name.as_str()).collect()).collect();
		assert_eq!(names, [vec!["a", "d"], vec!["b"], vec!["c"]]);
		assert!(groups[2].alone().is_some());
		assert!(groups[1].alone().is_none());
		assert_eq!(groups[0].mods(), ["mod_a", "mod_d"]);
	}

	#[test]
	fn source() {
		let tests = [test("menu/a", Mode::Menu, "p(1);")];
		let group = Group { mode: Mode::Menu, tests: tests.iter().collect() };
		assert_eq!(
			group.source(),
			"::logInfo(\"PROBE_SECTION menu/a\");\ntry { (function() {\np(1);\n}).call(::getroottable()); } catch (e) { ::logInfo(\"PROBE_SECTION_FAIL \" + e); }\n"
		);
	}

	#[test]
	fn names_escaped() {
		let tests = [test("it's \"q\" \\ b", Mode::Menu, "")];
		let group = Group { mode: Mode::Menu, tests: tests.iter().collect() };
		assert!(group.source().starts_with("::logInfo(\"PROBE_SECTION it's \\\"q\\\" \\\\ b\");\n"), "{}", group.source());
	}
}
