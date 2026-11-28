//! The game's `log.html`, as both engines write it.
//!
//! The game writes each message into the page raw, unescaped (a test's `<b>` or `&amp;` is
//! literally there), so a row's text is cut out by the row's own markup, never by
//! stripping tags:
//!
//! ```text
//! <div class="row L"><div class="entry-container"><div class="time">T</div>
//! <div class="tag">G</div><div class="text">TEXT</div></div>[<div class="stacktrace-container">
//! ...</div>]</div>
//! ```

const ROW_START: &str = "<div class=\"row ";
const TEXT_START: &str = "<div class=\"text\">";
const STACK_START: &str = "</div></div><div class=\"stacktrace-container\">";
const ROW_END: &str = "</div></div></div>";
/// What the original appends to a message it cut at its ~3000-byte limit.
const OVERFLOW: &str = "</div></div></div>[CRITICAL] Buffer overflow while using format(...)</div>";

/// Appended to a message the game cut.
pub const CUT: &str = " [!! CUT by the game's ~3000-byte log limit; use ::BbTest.out]";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
	/// The row's class: `info`, `warning`, `error`, ...
	pub level: String,
	pub time: String,
	pub tag: String,
	/// The message as written, or for a script error the message, " | " and its stack
	/// trace flattened.
	pub text: String,
	/// Whether it's an uncaught script error's row (it has a stack trace).
	pub stack: bool,
}

/// The rows of a `log.html` page, in order. A row still being written is kept whole.
pub fn rows(page: &str) -> Vec<Row> {
	page.split(ROW_START).skip(1).map(row).collect()
}

fn row(chunk: &str) -> Row {
	let level = chunk.split('"').next().unwrap_or("").to_string();
	let time = between(chunk, "<div class=\"time\">", "</div>").unwrap_or("").to_string();
	let tag = between(chunk, "<div class=\"tag\">", "</div>").unwrap_or("").to_string();
	let Some(start) = chunk.find(TEXT_START) else {
		return Row { level, time, tag, text: String::new(), stack: false };
	};
	let rest = &chunk[start + TEXT_START.len()..];
	if let Some(at) = rest.find(STACK_START) {
		let trace = &rest[at + STACK_START.len()..];
		// The last row is followed by the page's end.
		let trace = flatten_divs(trace.find("</body>").map_or(trace, |end| &trace[..end]));
		let text = format!("{} | {}", &rest[..at], trace.split_whitespace().collect::<Vec<_>>().join(" "));
		return Row { level, time, tag, text, stack: true };
	}
	let mut text = strip_row_end(rest).to_string();
	if let Some(cut) = text.strip_suffix(OVERFLOW) {
		text = format!("{cut}{CUT}");
	}
	Row { level, time, tag, text, stack: false }
}

fn between<'a>(s: &'a str, start: &str, end: &str) -> Option<&'a str> {
	let from = s.find(start)? + start.len();
	let len = s[from..].find(end)?;
	Some(&s[from..from + len])
}

/// The text before the row's end markup: a row ends where the next begins, the last one
/// may be followed by the page's closing tags.
fn strip_row_end(rest: &str) -> &str {
	let trimmed = rest.trim_end();
	for tail in ["</div></body></html>", ""] {
		let mut s = trimmed;
		if !tail.is_empty() {
			let Some(t) = strip_suffix_spaced(s, tail) else { continue };
			s = t;
		}
		if let Some(text) = s.strip_suffix(ROW_END) {
			return text;
		}
	}
	rest
}

/// `s` without `tail`, where whitespace may separate `tail`'s tags.
fn strip_suffix_spaced<'a>(s: &'a str, tail: &str) -> Option<&'a str> {
	let mut s = s;
	let tags: Vec<&str> = tail.split_inclusive('>').collect();
	for tag in tags.iter().rev() {
		s = s.trim_end().strip_suffix(tag)?;
	}
	Some(s)
}

/// `<div ...>` and `</div>` replaced by spaces; everything else, `<Unknown>` too, kept.
fn flatten_divs(s: &str) -> String {
	let mut out = String::with_capacity(s.len());
	let mut rest = s;
	while let Some(at) = rest.find('<') {
		out.push_str(&rest[..at]);
		let tag = &rest[at..];
		let is_div = tag.starts_with("<div") || tag.starts_with("</div");
		match tag.find('>') {
			Some(end) if is_div => {
				out.push(' ');
				rest = &tag[end + 1..];
			}
			_ => {
				out.push('<');
				rest = &tag[1..];
			}
		}
	}
	out.push_str(rest);
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	fn page(rows: &[&str]) -> String {
		format!("<html><body><div class=\"log\">{}</div></body></html>", rows.concat())
	}

	fn row(level: &str, tag: &str, text: &str) -> String {
		format!(
			"<div class=\"row {level}\"><div class=\"entry-container\"><div class=\"time\">12:00</div><div class=\"tag\">{tag}</div><div class=\"text\">{text}</div></div></div>"
		)
	}

	#[test]
	fn raw_text() {
		let rows = rows(&page(&[&row("info", "script", "PROBE a = string <b>x</b> &amp;"), &row("warning", "ui", "w")]));
		assert_eq!(rows.len(), 2);
		assert_eq!(rows[0].text, "PROBE a = string <b>x</b> &amp;");
		assert_eq!((rows[0].level.as_str(), rows[0].tag.as_str(), rows[0].time.as_str()), ("info", "script", "12:00"));
		assert_eq!(rows[1].text, "w");
		assert!(!rows[0].stack);
	}

	#[test]
	fn stack_trace() {
		let chunk = "<div class=\"row error\"><div class=\"entry-container\"><div class=\"time\">t</div><div class=\"tag\">script</div><div class=\"text\">the index 'x' does not exist</div></div><div class=\"stacktrace-container\"><div class=\"function\">f &lt; <Unknown></div>\n<div>line 3</div></div></div>";
		let rows = rows(&page(&[chunk]));
		assert_eq!(rows[0].text, "the index 'x' does not exist | f &lt; <Unknown> line 3");
		assert!(rows[0].stack);
	}

	#[test]
	fn cut_message() {
		let chunk = format!(
			"<div class=\"row info\"><div class=\"entry-container\"><div class=\"time\">t</div><div class=\"tag\">s</div><div class=\"text\">long{OVERFLOW}{ROW_END}"
		);
		assert_eq!(rows(&page(&[&chunk]))[0].text, format!("long{CUT}"));
	}

	#[test]
	fn row_being_written() {
		let rows = rows("<div class=\"row info\"><div class=\"entry-container\"><div class=\"time\">t</div><div class=\"tag\">s</div><div class=\"text\">PROBE par");
		assert_eq!(rows[0].text, "PROBE par");
	}
}
