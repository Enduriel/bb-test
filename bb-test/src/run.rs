//! `bb-test run`: the tests in launches, and a verdict for each test.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bb_test_core::compare::{self, Divergences, Report};
use bb_test_core::group::{self, Group};
use bb_test_core::harness::HarnessRun;
use bb_test_core::output::{self, RunOutput, Section};
use bb_test_core::test_file::{Mode, TestFile};

use crate::collector::Collector;
use crate::launch::{Ended, Engine};
use crate::shots::Shots;

pub struct Options {
	pub tests: Vec<PathBuf>,
	/// One engine, or both: then each test's output is also compared between them.
	pub engines: Vec<Engine>,
	/// The known differences between the engines (`divergences.txt` files).
	pub divergences: Vec<PathBuf>,
	pub mods: Vec<PathBuf>,
	pub out: PathBuf,
	/// Seconds a launch may take, over the tests' own and the mode's default.
	pub timeout: Option<u64>,
	/// Write each test's output as its `.expected.txt`.
	pub bless: bool,
}

/// One test's result: passed when it has no problems.
struct Verdict {
	name: String,
	problems: Vec<String>,
	/// Its lines, if it ran.
	lines: Option<Vec<String>>,
}

/// Runs the tests; returns whether all passed.
pub fn run(options: &Options) -> Result<bool, String> {
	let tests = bb_test_core::test_file::find(&options.tests)?;
	if tests.is_empty() {
		return Err("no tests found".to_string());
	}
	let divergences = Divergences::read(&options.divergences.iter().map(PathBuf::as_path).collect::<Vec<_>>())?;
	let collector = if options.engines.iter().any(Engine::page_reaches_runner) { Some(Collector::start()?) } else { None };
	let groups = group::groups(&tests);
	let both = options.engines.len() > 1;
	let mut verdicts = Vec::new();
	let mut per_engine = Vec::new();
	for engine in &options.engines {
		println!(
			"{} test(s) in {} launch(es) on {}; mods: {}",
			tests.len(),
			groups.len(),
			engine.name(),
			options.mods.iter().filter_map(|m| m.file_name()).map(|n| n.to_string_lossy()).collect::<Vec<_>>().join(", ")
		);
		let out = if both { options.out.join(engine.id()) } else { options.out.clone() };
		let collector = collector.as_ref().filter(|_| engine.page_reaches_runner());
		let mut these = Vec::new();
		for (i, group) in groups.iter().enumerate() {
			these.extend(run_group(options, engine, collector, group, &out.join(format!("launch-{}", i + 1)))?);
		}
		per_engine.push(these);
		println!();
	}
	if let [first, second] = &per_engine[..] {
		verdicts.extend(compare_engines(&tests, first, second, [options.engines[0].id(), options.engines[1].id()], &divergences));
	}
	for (engine, these) in options.engines.iter().zip(&mut per_engine) {
		for verdict in these.iter_mut().filter(|_| both) {
			verdict.name = format!("{} on {}", verdict.name, engine.id());
		}
	}
	verdicts.splice(0..0, per_engine.into_iter().flatten());
	let failed: Vec<&Verdict> = verdicts.iter().filter(|v| !v.problems.is_empty()).collect();
	println!("\n{} passed, {} failed", verdicts.len() - failed.len(), failed.len());
	for verdict in &failed {
		println!("FAIL {}", verdict.name);
		for problem in &verdict.problems {
			println!("    {}", problem.replace('\n', "\n    "));
		}
	}
	Ok(failed.is_empty())
}

/// Each test's lines on the first engine compared with the second's, as one verdict a test.
fn compare_engines(tests: &[TestFile], first: &[Verdict], second: &[Verdict], engines: [&str; 2], divergences: &Divergences) -> Vec<Verdict> {
	let mut verdicts = Vec::new();
	let mut compared = std::collections::BTreeSet::new();
	let lines = |verdicts: &[Verdict], name: &str| verdicts.iter().find(|v| v.name == name).and_then(|v| v.lines.clone());
	for test in tests {
		let name = format!("{} ({} vs {})", test.name, engines[0], engines[1]);
		let (Some(theirs), Some(ours)) = (lines(first, &test.name), lines(second, &test.name)) else {
			verdicts.push(Verdict { name, problems: vec!["not compared: it didn't run on both".to_string()], lines: None });
			continue;
		};
		let probe = |lines: &[String]| -> Vec<String> { lines.iter().filter(|l| l.starts_with("PROBE ")).cloned().collect() };
		let mut report = Report::default();
		compare::compare(&test.name, &probe(&theirs), &probe(&ours), test.compare, divergences, engines[0], &mut report);
		compared.insert(test.name.clone());
		let mut problems = report.mismatches;
		problems.extend(report.stale);
		verdicts.push(Verdict { name, problems, lines: None });
	}
	let unused = divergences.unused_globs(&compared);
	if !unused.is_empty() {
		verdicts.push(Verdict { name: "the divergence list".to_string(), problems: unused, lines: None });
	}
	verdicts
}

fn run_group(options: &Options, engine: &Engine, collector: Option<&Collector>, group: &Group, dir: &Path) -> Result<Vec<Verdict>, String> {
	let alone = group.alone();
	let read = |path: &Option<PathBuf>| -> Result<Option<String>, String> {
		path.as_ref().map(|p| fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))).transpose()
	};
	let (setup, preload, js) = match alone {
		Some(test) => (read(&test.setup)?, read(&test.preload)?, read(&test.js)?),
		None => (None, None, None),
	};
	let source = group.source();
	let mods = group.mods();
	let harness = HarnessRun {
		mode: &group.mode,
		mods: &mods,
		tests: Some(&source),
		setup: setup.as_deref(),
		preload: preload.as_deref(),
		js: js.as_deref(),
		port: collector.map_or(0, |c| c.port),
	};
	let timeout = timeout(options, group);
	let names: Vec<&str> = group.tests.iter().map(|t| t.name.as_str()).collect();
	println!("\n{} ({}): {}", dir.display(), group.mode, names.join(", "));
	let take = || collector.map(Collector::take).unwrap_or_default();
	take();
	let shots = engine.gamescope_log(dir).map(|gamescope_log| Shots { dir: dir.join("shots"), gamescope_log });
	if let Some(collector) = collector {
		collector.shots(shots);
	}
	let launch = engine.launch(dir, &options.mods, &harness.zip(), timeout);
	if let Some(collector) = collector {
		collector.shots(None);
	}
	let launch = launch?;
	let output = RunOutput::read(&launch.rows, &take());
	println!("  log: {}\n  console: {}", launch.log.display(), launch.console.display());
	for error in &output.errors {
		println!("  error in the log: {error}");
	}

	let mut shared = launch.problems.clone();
	let ended = match &launch.ended {
		Ended::Done => "done".to_string(),
		Ended::TimedOut => format!("the launch timed out after {}s before the tests were done", timeout.as_secs()),
		Ended::Exited(how) => format!("{how} before the tests were done"),
	};
	// For scripts that read a run's files: `done`, or how the launch ended instead.
	write_lines(&dir.join("ended.txt"), std::slice::from_ref(&ended))?;
	if launch.ended != Ended::Done {
		shared.push(ended);
	}
	if !output.begun {
		shared.push("the tests never started: the harness didn't run (see the log)".to_string());
	}
	let preamble = output.sections.iter().find(|s| s.name.is_empty());
	let results = dir.join("results");
	let mut verdicts = Vec::new();
	for test in &group.tests {
		let mut problems = shared.clone();
		for failure in preamble.map(|s| s.failures.as_slice()).unwrap_or_default() {
			match failure.strip_prefix("PROBE_MISSING_MOD ") {
				Some(id) if test.mods.iter().any(|m| m == id) => problems.push(format!("needs {id}, which isn't loaded")),
				Some(_) => {}
				None => problems.push(failure.clone()),
			}
		}
		let section = output.sections.iter().find(|s| s.name == test.name);
		match section {
			Some(section) => {
				problems.extend(judge(test, section, options.bless)?);
				if options.bless {
					bless(test, section, engine.name(), &mut problems)?;
				}
				write_lines(&results.join(format!("{}.txt", test.name)), &section.lines)?;
			}
			None if output.begun => problems.push("no output: it never ran".to_string()),
			None => {}
		}
		verdicts.push(Verdict { name: test.name.clone(), problems, lines: section.map(|s| s.lines.clone()) });
	}
	Ok(verdicts)
}

/// The problems with one test's output: its failures, and, unless `blessing`, how it
/// differs from its `.expected.txt` if it has one.
fn judge(test: &TestFile, section: &Section, blessing: bool) -> Result<Vec<String>, String> {
	let mut problems = section.failures.clone();
	// A test that threw fails, whatever its expected output says.
	problems.extend(section.lines.iter().filter(|l| l.starts_with("PROBE_SECTION_FAIL")).cloned());
	let untyped: Vec<&String> = section.lines.iter().filter(|l| !output::is_typed(l)).collect();
	if let Some(first) = untyped.first() {
		problems.push(format!("{} line(s) without a type, the first: {first}", untyped.len()));
	}
	if blessing {
		return Ok(problems);
	}
	if let Some(path) = &test.expected {
		let expected = compare::expected_lines(&fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?);
		let mut report = Report::default();
		let none = Divergences::default();
		let lines: Vec<String> = section.lines.iter().filter(|l| l.starts_with("PROBE ")).cloned().collect();
		let expected: Vec<String> = expected.into_iter().filter(|l| l.starts_with("PROBE ")).collect();
		compare::compare(&test.name, &expected, &lines, test.compare, &none, "expected", &mut report);
		problems.extend(report.mismatches);
	}
	Ok(problems)
}

/// Writes a test's output as its `.expected.txt`, if it passed otherwise (`problems`
/// empty): a failure, or a launch that didn't finish, is never recorded as expected.
fn bless(test: &TestFile, section: &Section, engine: &str, problems: &mut Vec<String>) -> Result<(), String> {
	if !problems.is_empty() {
		problems.push("not recorded as its expected output: it failed".to_string());
		return Ok(());
	}
	let path = expected_path(test);
	let mut text = format!("# recorded by bb-test on {engine}\n");
	text.extend(section.lines.iter().map(|l| format!("{l}\n")));
	fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

fn expected_path(test: &TestFile) -> PathBuf {
	let stem = test.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
	test.path.with_file_name(format!("{stem}.expected.txt"))
}

fn timeout(options: &Options, group: &Group) -> Duration {
	let default = match group.mode {
		Mode::Menu => 300,
		Mode::Campaign(_) => 600,
	};
	let own = group.tests.iter().filter_map(|t| t.timeout).max();
	Duration::from_secs(options.timeout.or(own).unwrap_or(default))
}

fn write_lines(path: &Path, lines: &[String]) -> Result<(), String> {
	if let Some(parent) = path.parent() {
		fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
	}
	fs::write(path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
	use super::*;
	use bb_test_core::test_file::Compare;

	fn dir(name: &str) -> PathBuf {
		let dir = std::env::temp_dir().join(format!("bb-test-run-{name}-{}", std::process::id()));
		let _ = fs::remove_dir_all(&dir);
		fs::create_dir_all(&dir).unwrap();
		dir
	}

	fn test_in(dir: &Path, expected: Option<&str>) -> TestFile {
		let path = dir.join("t.nut");
		let expected = expected.map(|text| {
			let file = dir.join("t.expected.txt");
			fs::write(&file, text).unwrap();
			file
		});
		TestFile {
			name: "t".to_string(),
			path,
			source: String::new(),
			mode: Mode::Menu,
			mods: Vec::new(),
			compare: Compare::Exact,
			timeout: None,
			js: None,
			setup: None,
			preload: None,
			expected,
		}
	}

	fn section(lines: &[&str]) -> Section {
		Section { name: "t".to_string(), lines: lines.iter().map(|l| l.to_string()).collect(), failures: Vec::new() }
	}

	#[test]
	fn a_throw_fails_even_when_expected() {
		let dir = dir("throw");
		let test = test_in(&dir, Some("PROBE a = integer 1\nPROBE_SECTION_FAIL boom\n"));
		let problems = judge(&test, &section(&["PROBE a = integer 1", "PROBE_SECTION_FAIL boom"]), false).unwrap();
		assert_eq!(problems, ["PROBE_SECTION_FAIL boom"]);
		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn the_engines_are_compared_test_by_test() {
		let dir = dir("engines");
		let (mut a, mut b) = (test_in(&dir, None), test_in(&dir, None));
		b.name = "u".to_string();
		a.name = "t".to_string();
		let verdict = |name: &str, lines: Option<&[&str]>| Verdict {
			name: name.to_string(),
			problems: Vec::new(),
			lines: lines.map(|l| l.iter().map(|s| s.to_string()).collect()),
		};
		// Launch order differs from test order; u didn't run on the second engine.
		let first = [verdict("u", Some(&["PROBE x = integer 1"])), verdict("t", Some(&["PROBE_SECTION_FAIL e", "PROBE a = integer 1"]))];
		let second = [verdict("t", Some(&["PROBE a = float 1"])), verdict("u", None)];
		let verdicts = compare_engines(&[a, b], &first, &second, ["original", "modern"], &Divergences::default());
		assert_eq!(verdicts.len(), 2);
		assert_eq!(verdicts[0].name, "t (original vs modern)");
		assert_eq!(verdicts[0].problems.len(), 1, "{:?}", verdicts[0].problems);
		assert!(verdicts[0].problems[0].contains("original: integer 1"), "{:?}", verdicts[0].problems);
		assert_eq!(verdicts[1].problems, ["not compared: it didn't run on both"]);
		let _ = fs::remove_dir_all(&dir);
	}

	#[test]
	fn bless_records_only_a_pass() {
		let dir = dir("bless");
		let test = test_in(&dir, None);
		let failing = section(&["PROBE a = integer 1", "PROBE_SECTION_FAIL boom"]);
		let mut problems = judge(&test, &failing, true).unwrap();
		bless(&test, &failing, "the modern engine", &mut problems).unwrap();
		assert_eq!(problems, ["PROBE_SECTION_FAIL boom", "not recorded as its expected output: it failed"]);
		assert!(!expected_path(&test).exists());

		let passing = section(&["PROBE a = integer 1"]);
		let mut problems = judge(&test, &passing, true).unwrap();
		bless(&test, &passing, "the modern engine", &mut problems).unwrap();
		assert!(problems.is_empty());
		assert_eq!(fs::read_to_string(expected_path(&test)).unwrap(), "# recorded by bb-test on the modern engine\nPROBE a = integer 1\n");
		let _ = fs::remove_dir_all(&dir);
	}
}
