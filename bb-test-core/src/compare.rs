//! Comparing a test's lines with what was expected: its `.expected.txt`, or the other
//! engine's output. Known, accepted differences are listed in a `divergences.txt`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::output::{normalize, split_line};
use crate::test_file::Compare;

/// The known, accepted differences: lines `test | key | reason`. A key with one `*`
/// matches every key with that prefix and suffix.
#[derive(Default)]
pub struct Divergences {
	exact: BTreeMap<(String, String), String>,
	globs: Vec<(String, String, String)>,
	/// The globs that excused a difference, by index.
	used: RefCell<BTreeSet<usize>>,
}

impl Divergences {
	/// Reads the files that exist of `paths`, in order.
	pub fn read(paths: &[&Path]) -> Result<Divergences, String> {
		let mut divergences = Divergences::default();
		for path in paths {
			let Ok(text) = std::fs::read_to_string(path) else { continue };
			divergences.add(&text).map_err(|e| format!("{}: {e}", path.display()))?;
		}
		Ok(divergences)
	}

	fn add(&mut self, text: &str) -> Result<(), String> {
		for line in text.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
			// " | " with spaces: a key may contain a bare '|'.
			let parts: Vec<&str> = line.splitn(3, " | ").map(str::trim).collect();
			let [test, key, reason] = parts[..] else {
				return Err(format!("expected `test | key | reason`: {line}"));
			};
			match key.split_once('*') {
				Some((prefix, suffix)) => self.globs.push((test.into(), prefix.into(), suffix.into())),
				None => {
					self.exact.insert((test.into(), key.into()), reason.into());
				}
			}
		}
		Ok(())
	}

	/// Whether a difference at `key` of `test` is listed, marking a glob that excuses it.
	fn excuses(&self, test: &str, key: &str) -> bool {
		if self.exact.contains_key(&(test.to_string(), key.to_string())) {
			return true;
		}
		let glob = self.globs.iter().position(|(t, prefix, suffix)| {
			t == test && key.len() >= prefix.len() + suffix.len() && key.starts_with(prefix.as_str()) && key.ends_with(suffix.as_str())
		});
		if let Some(glob) = glob {
			self.used.borrow_mut().insert(glob);
		}
		glob.is_some()
	}

	/// The globs of `tests` that excused nothing, as problems: a listed difference that's
	/// gone must be removed from the list.
	pub fn unused_globs(&self, tests: &BTreeSet<String>) -> Vec<String> {
		let used = self.used.borrow();
		self.globs
			.iter()
			.enumerate()
			.filter(|(i, (test, _, _))| tests.contains(test) && !used.contains(i))
			.map(|(_, (test, prefix, suffix))| format!("{test} | {prefix}*{suffix}: listed, but no difference matches it"))
			.collect()
	}
}

/// The result of comparing tests.
#[derive(Debug, Default)]
pub struct Report {
	/// Lines that differ, each with both sides.
	pub mismatches: Vec<String>,
	/// Listed divergences whose lines now match.
	pub stale: Vec<String>,
	pub checked: usize,
	pub diverged: usize,
}

impl Report {
	pub fn passed(&self) -> bool {
		self.mismatches.is_empty() && self.stale.is_empty()
	}
}

/// Compares `test`'s lines: `ours` against `expected` (`theirs_name` names the expected
/// side in messages, e.g. "expected" or "original"). Lines are compared by key; a key
/// logged more than once, by its values in order.
pub fn compare(
	test: &str,
	expected: &[String],
	ours: &[String],
	how: Compare,
	divergences: &Divergences,
	theirs_name: &str,
	report: &mut Report,
) {
	let entries = |lines: &[String]| -> Vec<(String, String)> {
		lines.iter().map(|l| split_line(l)).map(|(k, v)| (k.to_string(), v.to_string())).collect()
	};
	let (expected, ours) = (entries(expected), entries(ours));
	// Each key's values in order: a key logged more than once is compared value by value.
	let by_key = |entries: &[(String, String)]| {
		let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
		for (k, v) in entries {
			map.entry(k.clone()).or_default().push(v.clone());
		}
		map
	};
	let (expected_map, ours_map) = (by_key(&expected), by_key(&ours));
	// The key in messages, with its occurrence after the first (`key #2`).
	let label = |key: &str, i: usize| if i == 0 { key.to_string() } else { format!("{key} #{}", i + 1) };
	let width = theirs_name.len().max(4);
	let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
	for (key, want) in &expected {
		report.checked += 1;
		let i = seen.entry(key.as_str()).or_default();
		let got = ours_map.get(key).and_then(|values| values.get(*i)).map(String::as_str);
		let at = label(key, *i);
		*i += 1;
		let matches = got == Some(want.as_str());
		let listed = if matches {
			divergences.exact.contains_key(&(test.to_string(), key.clone()))
		} else {
			divergences.excuses(test, key)
		};
		match (matches, listed) {
			(true, false) => {}
			(true, true) => report.stale.push(format!("{test} | {at}: listed as a divergence but now matches")),
			(false, true) => report.diverged += 1,
			(false, false) => report.mismatches.push(format!(
				"{test} | {at}\n    {theirs_name:<width$}: {want}\n    {:<width$}: {}",
				"ours",
				got.unwrap_or("<missing>")
			)),
		}
	}
	if how == Compare::Exact {
		let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
		for (key, value) in &ours {
			let i = seen.entry(key.as_str()).or_default();
			let at = label(key, *i);
			*i += 1;
			let in_expected = expected_map.get(key).map_or(0, Vec::len);
			if *i > in_expected && !divergences.excuses(test, key) {
				report.mismatches.push(format!("{test} | {at}\n    {theirs_name:<width$}: <missing>\n    {:<width$}: {value}", "ours"));
			}
		}
	}
}

/// An `.expected.txt` file's lines: `#` comments left out, whitespace collapsed.
pub fn expected_lines(text: &str) -> Vec<String> {
	text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).map(normalize).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn lines(l: &[&str]) -> Vec<String> {
		l.iter().map(|s| s.to_string()).collect()
	}

	#[test]
	fn exact_and_subset() {
		let none = Divergences::default();
		let expected = lines(&["PROBE a = integer 1", "PROBE b = string x"]);
		let mut report = Report::default();
		compare("t", &expected, &lines(&["PROBE a = integer 1", "PROBE b = string x"]), Compare::Exact, &none, "expected", &mut report);
		assert!(report.passed());
		assert_eq!(report.checked, 2);

		let mut report = Report::default();
		let ours = lines(&["PROBE a = float 1", "PROBE b = string x", "PROBE c = null"]);
		compare("t", &expected, &ours, Compare::Exact, &none, "expected", &mut report);
		assert_eq!(report.mismatches.len(), 2, "{:?}", report.mismatches);

		let mut report = Report::default();
		compare("t", &expected, &ours, Compare::Subset, &none, "expected", &mut report);
		assert_eq!(report.mismatches.len(), 1);
	}

	#[test]
	fn listed_differences() {
		let mut divergences = Divergences::default();
		divergences.add("# comment\nt | a | why\nt | g * | glob\nt | gone * | stale glob\n").unwrap();
		let expected = lines(&["PROBE a = integer 1", "PROBE g 1 = integer 1", "PROBE same = integer 1"]);
		let ours = lines(&["PROBE a = integer 2", "PROBE g 1 = integer 2", "PROBE same = integer 1"]);
		let mut report = Report::default();
		compare("t", &expected, &ours, Compare::Exact, &divergences, "original", &mut report);
		assert!(report.passed(), "{report:?}");
		assert_eq!(report.diverged, 2);
		let tests = BTreeSet::from(["t".to_string()]);
		assert_eq!(divergences.unused_globs(&tests), ["t | gone *: listed, but no difference matches it"]);

		let mut report = Report::default();
		compare("t", &lines(&["PROBE a = integer 1"]), &lines(&["PROBE a = integer 1"]), Compare::Exact, &divergences, "original", &mut report);
		assert_eq!(report.stale.len(), 1);
		assert!(divergences.add("t | only two").is_err());
	}

	#[test]
	fn repeated_keys_in_order() {
		let none = Divergences::default();
		let twice = lines(&["PROBE k = integer 1", "PROBE other = null", "PROBE k = integer 2"]);
		let mut report = Report::default();
		compare("t", &twice, &twice, Compare::Exact, &none, "expected", &mut report);
		assert!(report.passed(), "{report:?}");
		assert_eq!(report.checked, 3);

		// Swapped values differ at both; one value short is missing; one more is extra.
		let mut report = Report::default();
		compare("t", &twice, &lines(&["PROBE k = integer 2", "PROBE other = null", "PROBE k = integer 1"]), Compare::Exact, &none, "expected", &mut report);
		assert_eq!(report.mismatches.len(), 2, "{:?}", report.mismatches);
		let mut report = Report::default();
		compare("t", &twice, &lines(&["PROBE k = integer 1", "PROBE other = null"]), Compare::Exact, &none, "expected", &mut report);
		assert_eq!(report.mismatches, ["t | k #2\n    expected: integer 2\n    ours    : <missing>"]);
		let mut report = Report::default();
		let more = lines(&["PROBE k = integer 1", "PROBE other = null", "PROBE k = integer 2", "PROBE k = integer 3"]);
		compare("t", &twice, &more, Compare::Exact, &none, "expected", &mut report);
		assert_eq!(report.mismatches, ["t | k #3\n    expected: <missing>\n    ours    : integer 3"]);
		let mut report = Report::default();
		compare("t", &twice, &more, Compare::Subset, &none, "expected", &mut report);
		assert!(report.passed(), "{report:?}");
	}

	#[test]
	fn glob_excusing_an_extra_line_is_used() {
		let mut divergences = Divergences::default();
		divergences.add("t | extra * | ours logs more\n").unwrap();
		let mut report = Report::default();
		let ours = lines(&["PROBE a = integer 1", "PROBE extra 1 = integer 2"]);
		compare("t", &lines(&["PROBE a = integer 1"]), &ours, Compare::Exact, &divergences, "original", &mut report);
		assert!(report.passed(), "{report:?}");
		assert!(divergences.unused_globs(&BTreeSet::from(["t".to_string()])).is_empty());
	}

	#[test]
	fn expected_file() {
		assert_eq!(expected_lines("# captured\nPROBE a  =  integer 1\n\n"), ["PROBE a = integer 1"]);
	}
}
