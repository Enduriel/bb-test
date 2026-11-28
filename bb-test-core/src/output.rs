//! A run's output: its `PROBE` lines per test, read from the log's rows (docs/format.md,
//! "Output").

use crate::log_html::Row;

/// The `typeof` names a line's value may start with.
pub const TYPES: [&str; 13] = [
	"null", "integer", "float", "bool", "string", "table", "array", "function", "class", "instance", "generator",
	"userdata", "thread",
];

const LOG_START: &str = "PROBE_LOG ";
const SECTION: &str = "PROBE_SECTION ";
const SECTION_FAIL: &str = "PROBE_SECTION_FAIL";

/// One test's lines.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
	pub name: String,
	/// `PROBE key = value` lines (and `PROBE_SECTION_FAIL` ones), whitespace collapsed.
	pub lines: Vec<String>,
	/// Failures the harness reported while it ran (`PROBE_FAIL`, `PROBE_CHECK_FAIL`,
	/// `PROBE_MISSING_MOD`).
	pub failures: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunOutput {
	/// Whether the harness started the tests.
	pub begun: bool,
	/// Whether the run ended with `PROBE_DONE`.
	pub done: bool,
	pub sections: Vec<Section>,
	/// Script errors and critical rows from the tests' start to `PROBE_DONE`.
	pub errors: Vec<String>,
}

impl RunOutput {
	/// The output of a run whose log has `rows` and whose UI part sent `messages` (key,
	/// text) to the runner directly. The messages go to the last section.
	pub fn read(rows: &[Row], messages: &[(String, String)]) -> RunOutput {
		let end = rows.iter().position(|r| r.text.starts_with("PROBE_DONE"));
		let rows = &rows[..end.map_or(rows.len(), |i| i + 1)];
		let mut out = RunOutput { done: end.is_some(), ..RunOutput::default() };
		let mut lines = Vec::new();
		let mut windows = log_windows(rows).into_iter();
		let mut parts = Parts::default();
		let mut chunks = Parts::default();
		for row in rows {
			let text = row.text.as_str();
			if text.starts_with("PROBE_BEGIN") {
				out.begun = true;
			} else if out.begun && !text.starts_with("PROBE") && (row.stack || row.level == "error" || row.level == "critical") {
				out.errors.push(normalize(text));
			}
			if let Some(rest) = text.strip_prefix("PROBE_PART ") {
				if let Some((key, value)) = parts.add(rest) {
					lines.push(normalize(&format!("PROBE {key} = string {value}")));
				}
			} else if let Some(rest) = text.strip_prefix("PROBE_JS ") {
				if let Some((key, value)) = chunks.add(rest) {
					lines.push(normalize(&format!("PROBE {} = string {}", percent_decode(&key), percent_decode(&value))));
				}
			} else if !row.stack && log_key(text).is_some() {
				lines.extend(windows.next().unwrap_or_default());
			} else if is_failure(text) || text.starts_with("PROBE ") || text.starts_with(SECTION) || text.starts_with(SECTION_FAIL) {
				lines.push(normalize(text));
			}
		}
		for (key, text) in messages {
			lines.push(normalize(&format!("PROBE {key} = string {text}")));
		}
		out.sections = sections(lines);
		out
	}
}

fn is_failure(text: &str) -> bool {
	["PROBE_FAIL", "PROBE_CHECK_FAIL", "PROBE_MISSING_MOD"].iter().any(|f| text.starts_with(f))
}

/// Lines into sections at each `PROBE_SECTION <name>`; lines before the first go to a
/// section named "". A section named again continues (a test that logs its own name, as
/// the earlier runners had tests do).
fn sections(lines: Vec<String>) -> Vec<Section> {
	let mut sections = vec![Section::default()];
	let mut current = 0;
	for line in lines {
		if let Some(name) = line.strip_prefix(SECTION) {
			let name = name.trim();
			current = sections.iter().position(|s| s.name == name).unwrap_or_else(|| {
				sections.push(Section { name: name.to_string(), ..Section::default() });
				sections.len() - 1
			});
		} else {
			let section = &mut sections[current];
			if is_failure(&line) {
				section.failures.push(line);
			} else {
				section.lines.push(line);
			}
		}
	}
	if sections[0].lines.is_empty() && sections[0].failures.is_empty() {
		sections.remove(0);
	}
	sections
}

/// Whitespace runs collapsed to one space, trimmed: how lines are compared.
pub fn normalize(text: &str) -> String {
	text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A `PROBE key = value` line's key and value.
pub fn split_line(line: &str) -> (&str, &str) {
	let line = line.strip_prefix("PROBE ").unwrap_or(line);
	line.split_once(" = ").unwrap_or((line, ""))
}

/// Whether a line's value starts with its type, as `::BbTest.log` writes it. A log
/// window's lines and a section's failure count as typed.
pub fn is_typed(line: &str) -> bool {
	if !line.starts_with("PROBE ") {
		return true;
	}
	let (key, value) = split_line(line);
	if key.ends_with(" log") || key.rsplit_once(" log ").is_some_and(|(_, i)| i.parse::<usize>().is_ok()) {
		return true;
	}
	let ty = value.split(' ').next().unwrap_or("");
	TYPES.contains(&ty)
}

/// The key of a row that opens a log window (`PROBE_LOG <key>`), whitespace collapsed.
/// A row without a key opens none.
fn log_key(text: &str) -> Option<String> {
	normalize(text).strip_prefix(LOG_START).map(String::from)
}

/// The log windows in `rows`, each as its lines. A row `PROBE_LOG <key>` opens a window;
/// the next row whose text starts with `PROBE` closes it. The rows in between, whatever
/// logged them, become `PROBE <key> log = <n> rows` and `PROBE <key> log <i> = <class>
/// <tag> <text>`. Uncaught script errors' rows are left out.
fn log_windows(rows: &[Row]) -> Vec<Vec<String>> {
	let mut windows = Vec::new();
	let mut open: Option<(String, Vec<String>)> = None;
	let close = |(key, inside): (String, Vec<String>), windows: &mut Vec<Vec<String>>| {
		let mut lines = vec![format!("PROBE {key} log = {} rows", inside.len())];
		lines.extend(inside.iter().enumerate().map(|(i, r)| format!("PROBE {key} log {} = {r}", i + 1)));
		windows.push(lines);
	};
	for row in rows.iter().filter(|r| !r.stack) {
		let text = normalize(&row.text);
		if text.starts_with("PROBE") {
			if let Some(window) = open.take() {
				close(window, &mut windows);
			}
			if let Some(key) = log_key(&text) {
				open = Some((key, Vec::new()));
			}
		} else if let Some((_, inside)) = &mut open {
			inside.push(normalize(&format!("{} {} {text}", row.level, row.tag)));
		}
	}
	if let Some(window) = open {
		close(window, &mut windows);
	}
	windows
}

/// Reassembles `<key> <i> <n> <data>` parts into a key's whole text.
#[derive(Default)]
struct Parts {
	key: String,
	count: usize,
	data: Vec<String>,
}

impl Parts {
	/// Adds a part; returns the key and text once its last part is in.
	fn add(&mut self, rest: &str) -> Option<(String, String)> {
		let mut fields = rest.splitn(4, ' ');
		let (key, i, n) = (fields.next()?, fields.next()?.parse::<usize>().ok()?, fields.next()?.parse::<usize>().ok()?);
		let data = fields.next().unwrap_or("");
		if i == 0 {
			*self = Parts { key: key.to_string(), count: n, data: Vec::new() };
		}
		if key != self.key || i != self.data.len() {
			return None;
		}
		self.data.push(data.to_string());
		(self.data.len() == self.count).then(|| (std::mem::take(&mut self.key), self.data.concat()))
	}
}

/// `%XX` escapes decoded (as `encodeURIComponent` wrote them); invalid UTF-8 replaced.
pub fn percent_decode(s: &str) -> String {
	let bytes = s.as_bytes();
	let mut out = Vec::with_capacity(bytes.len());
	let mut i = 0;
	while i < bytes.len() {
		let hex = |b: u8| (b as char).to_digit(16);
		if bytes[i] == b'%'
			&& i + 2 < bytes.len()
			&& let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
		{
			out.push((h * 16 + l) as u8);
			i += 3;
			continue;
		}
		out.push(bytes[i]);
		i += 1;
	}
	String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn row(level: &str, text: &str) -> Row {
		Row { level: level.to_string(), time: String::new(), tag: "script".to_string(), text: text.to_string(), stack: false }
	}

	fn lines(output: &RunOutput, section: &str) -> Vec<String> {
		output.sections.iter().find(|s| s.name == section).map(|s| s.lines.clone()).unwrap_or_default()
	}

	#[test]
	fn sections_and_failures() {
		let rows = [
			row("info", "PROBE_BEGIN mode=menu"),
			row("info", "PROBE_SECTION a"),
			row("info", "PROBE x  =  integer   1"),
			row("error", "PROBE_CHECK_FAIL x = integer 1, expected integer 2"),
			row("info", "PROBE_SECTION b"),
			row("info", "PROBE_SECTION_FAIL oops"),
			row("error", "some error"),
			row("info", "PROBE_DONE"),
			row("info", "PROBE late = integer 3"),
		];
		let out = RunOutput::read(&rows, &[]);
		assert!(out.begun && out.done);
		assert_eq!(lines(&out, "a"), ["PROBE x = integer 1"]);
		assert_eq!(out.sections[0].failures, ["PROBE_CHECK_FAIL x = integer 1, expected integer 2"]);
		assert_eq!(lines(&out, "b"), ["PROBE_SECTION_FAIL oops"]);
		assert_eq!(out.errors, ["some error"]);
	}

	#[test]
	fn a_section_named_again_continues() {
		let rows = [
			row("info", "PROBE_SECTION a"),
			row("info", "PROBE x = integer 1"),
			row("info", "PROBE_SECTION a"),
			row("info", "PROBE y = integer 2"),
		];
		let out = RunOutput::read(&rows, &[]);
		assert_eq!(out.sections.len(), 1);
		assert_eq!(lines(&out, "a"), ["PROBE x = integer 1", "PROBE y = integer 2"]);
	}

	#[test]
	fn parts_and_chunks() {
		let rows = [
			row("info", "PROBE_PART long 0 2 ab"),
			row("info", "PROBE_PART long 1 2 cd"),
			row("info", "PROBE_JS dom 0 1 a%20%3Cb%3E%C3%A9"),
			row("info", "PROBE_JS mh%20%3C%20999 0 1 true"),
			row("info", "PROBE_PART short 0 2 x"),
		];
		let out = RunOutput::read(&rows, &[("sent".to_string(), "t".to_string())]);
		assert!(!out.done);
		assert_eq!(
			lines(&out, ""),
			["PROBE long = string abcd", "PROBE dom = string a <b>é", "PROBE mh < 999 = string true", "PROBE sent = string t"]
		);
	}

	#[test]
	fn joined_parts_normalized() {
		// As every other line and the expected file are: a blessed value must match again.
		let rows = [
			row("info", "PROBE_PART long 0 2 a  b"),
			row("info", "PROBE_PART long 1 2 \n c "),
			row("info", "PROBE_JS dom 0 1 x%0A%20%20y%20"),
		];
		let out = RunOutput::read(&rows, &[]);
		assert_eq!(lines(&out, ""), ["PROBE long = string a b c", "PROBE dom = string x y"]);
	}

	#[test]
	fn windows() {
		let rows = [
			row("info", "PROBE_LOG w"),
			row("warning", "first"),
			Row { stack: true, ..row("error", "uncaught | trace") },
			row("info", "PROBE v = integer 1"),
			row("info", "PROBE_LOG empty"),
			row("info", "PROBE_DONE"),
		];
		let out = RunOutput::read(&rows, &[]);
		assert_eq!(
			lines(&out, ""),
			["PROBE w log = 1 rows", "PROBE w log 1 = warning script first", "PROBE v = integer 1", "PROBE empty log = 0 rows"]
		);
	}

	#[test]
	fn window_without_key() {
		// A `PROBE_LOG` with no key opens no window, and the windows after it stay in place.
		let rows = [
			row("info", "PROBE_LOG "),
			row("info", "PROBE a = integer 1"),
			row("info", "PROBE_LOG w"),
			row("info", "first"),
			row("info", "PROBE v = integer 1"),
		];
		let out = RunOutput::read(&rows, &[]);
		assert_eq!(
			lines(&out, ""),
			["PROBE a = integer 1", "PROBE w log = 1 rows", "PROBE w log 1 = info script first", "PROBE v = integer 1"]
		);
	}

	#[test]
	fn typed() {
		assert!(is_typed("PROBE a = integer 1"));
		assert!(is_typed("PROBE a = string"));
		assert!(is_typed("PROBE w log = 2 rows"));
		assert!(is_typed("PROBE w log 2 = info script x"));
		assert!(is_typed("PROBE_SECTION_FAIL e"));
		assert!(!is_typed("PROBE native x.y = native"));
		assert!(!is_typed("PROBE a = 1"));
	}
}
