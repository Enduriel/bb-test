//! The little JSON the runners' state files are: the records a run of the original
//! writes before each move or copy of the player's files (`[{"name": …, "sha256": …}]`,
//! `{"files": […], "dirs": […]}`), in the form Python's `json` writes them, so that the
//! earlier probe runner and bb-test each recover what the other left.

use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
	Null,
	Bool(bool),
	Number(f64),
	String(String),
	Array(Vec<Value>),
	Object(BTreeMap<String, Value>),
}

impl Value {
	pub fn as_str(&self) -> Option<&str> {
		match self {
			Value::String(s) => Some(s),
			_ => None,
		}
	}

	pub fn as_array(&self) -> Option<&[Value]> {
		match self {
			Value::Array(a) => Some(a),
			_ => None,
		}
	}

	/// The value at `key` of an object.
	pub fn get(&self, key: &str) -> Option<&Value> {
		match self {
			Value::Object(o) => o.get(key),
			_ => None,
		}
	}

	/// The document as text, indented by one space per level as `json.dumps(…, indent=1)`.
	pub fn to_text(&self) -> String {
		let mut out = String::new();
		self.write(&mut out, 0);
		out
	}

	fn write(&self, out: &mut String, depth: usize) {
		let indent = |out: &mut String, depth: usize| {
			out.push('\n');
			out.push_str(&" ".repeat(depth));
		};
		match self {
			Value::Null => out.push_str("null"),
			Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
			Value::Number(n) => {
				let _ = write!(out, "{n}");
			}
			Value::String(s) => write_string(out, s),
			Value::Array(items) if items.is_empty() => out.push_str("[]"),
			Value::Array(items) => {
				out.push('[');
				for (i, item) in items.iter().enumerate() {
					if i > 0 {
						out.push(',');
					}
					indent(out, depth + 1);
					item.write(out, depth + 1);
				}
				indent(out, depth);
				out.push(']');
			}
			Value::Object(fields) if fields.is_empty() => out.push_str("{}"),
			Value::Object(fields) => {
				out.push('{');
				for (i, (key, value)) in fields.iter().enumerate() {
					if i > 0 {
						out.push(',');
					}
					indent(out, depth + 1);
					write_string(out, key);
					out.push_str(": ");
					value.write(out, depth + 1);
				}
				indent(out, depth);
				out.push('}');
			}
		}
	}
}

/// An object of string fields.
pub fn record(fields: &[(&str, &str)]) -> Value {
	Value::Object(fields.iter().map(|(k, v)| (k.to_string(), Value::String(v.to_string()))).collect())
}

fn write_string(out: &mut String, s: &str) {
	out.push('"');
	for c in s.chars() {
		match c {
			'"' => out.push_str("\\\""),
			'\\' => out.push_str("\\\\"),
			'\n' => out.push_str("\\n"),
			'\r' => out.push_str("\\r"),
			'\t' => out.push_str("\\t"),
			c if (c as u32) < 0x20 => {
				let _ = write!(out, "\\u{:04x}", c as u32);
			}
			c => out.push(c),
		}
	}
	out.push('"');
}

/// The document in `text`, or none if it isn't one.
pub fn parse(text: &str) -> Option<Value> {
	let mut parser = Parser { chars: text.chars().peekable() };
	let value = parser.value()?;
	parser.space();
	parser.chars.next().is_none().then_some(value)
}

struct Parser<'a> {
	chars: std::iter::Peekable<std::str::Chars<'a>>,
}

impl Parser<'_> {
	fn space(&mut self) {
		while self.chars.next_if(|c| c.is_whitespace()).is_some() {}
	}

	fn value(&mut self) -> Option<Value> {
		self.space();
		match *self.chars.peek()? {
			'"' => {
				self.chars.next();
				self.string().map(Value::String)
			}
			'[' => {
				self.chars.next();
				let mut items = Vec::new();
				self.space();
				if self.chars.next_if_eq(&']').is_some() {
					return Some(Value::Array(items));
				}
				loop {
					items.push(self.value()?);
					self.space();
					match self.chars.next()? {
						',' => continue,
						']' => return Some(Value::Array(items)),
						_ => return None,
					}
				}
			}
			'{' => {
				self.chars.next();
				let mut fields = BTreeMap::new();
				self.space();
				if self.chars.next_if_eq(&'}').is_some() {
					return Some(Value::Object(fields));
				}
				loop {
					self.space();
					if self.chars.next()? != '"' {
						return None;
					}
					let key = self.string()?;
					self.space();
					if self.chars.next()? != ':' {
						return None;
					}
					fields.insert(key, self.value()?);
					self.space();
					match self.chars.next()? {
						',' => continue,
						'}' => return Some(Value::Object(fields)),
						_ => return None,
					}
				}
			}
			_ => {
				let mut word = String::new();
				while let Some(c) = self.chars.next_if(|c| c.is_ascii_alphanumeric() || "+-.".contains(*c)) {
					word.push(c);
				}
				match word.as_str() {
					"null" => Some(Value::Null),
					"true" => Some(Value::Bool(true)),
					"false" => Some(Value::Bool(false)),
					n => n.parse().ok().map(Value::Number),
				}
			}
		}
	}

	/// The rest of a string whose opening quote was read.
	fn string(&mut self) -> Option<String> {
		let mut s = String::new();
		loop {
			match self.chars.next()? {
				'"' => return Some(s),
				'\\' => match self.chars.next()? {
					'n' => s.push('\n'),
					't' => s.push('\t'),
					'r' => s.push('\r'),
					'b' => s.push('\u{8}'),
					'f' => s.push('\u{c}'),
					'u' => {
						let mut code = self.hex4()?;
						if (0xd800..0xdc00).contains(&code) && self.chars.next() == Some('\\') && self.chars.next() == Some('u') {
							code = 0x10000 + ((code - 0xd800) << 10) + (self.hex4()?.checked_sub(0xdc00)?);
						}
						s.push(char::from_u32(code)?);
					}
					other => s.push(other),
				},
				c => s.push(c),
			}
		}
	}

	fn hex4(&mut self) -> Option<u32> {
		let digits: String = (0..4).map(|_| self.chars.next()).collect::<Option<_>>()?;
		u32::from_str_radix(&digits, 16).ok()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn pythons_output_reads() {
		// json.dumps([{"name": "mod_msu 479 1.9.0 é\"x😀.zip", "sha256": "name"}], indent=1)
		let text = "[\n {\n  \"name\": \"mod_msu 479 1.9.0 \\u00e9\\\"x\\ud83d\\ude00.zip\",\n  \"sha256\": \"name\"\n }\n]";
		let value = parse(text).unwrap();
		let first = &value.as_array().unwrap()[0];
		assert_eq!(first.get("name").and_then(Value::as_str), Some("mod_msu 479 1.9.0 \u{e9}\"x\u{1f600}.zip"));
		assert_eq!(first.get("sha256").and_then(Value::as_str), Some("name"));
		assert_eq!(parse("[]"), Some(Value::Array(Vec::new())));
		assert_eq!(parse("{\"files\": [], \"dirs\": [\"data/x\"], \"n\": 1.5, \"b\": true}").unwrap().get("n"), Some(&Value::Number(1.5)));
		assert!(parse("[{\"name\": \"cut").is_none());
		assert!(parse("[] x").is_none());
	}

	#[test]
	fn written_as_python_writes_it() {
		let value = Value::Array(vec![record(&[("name", "a \"b\".zip"), ("sha256", "00")])]);
		assert_eq!(value.to_text(), "[\n {\n  \"name\": \"a \\\"b\\\".zip\",\n  \"sha256\": \"00\"\n }\n]");
		assert_eq!(parse(&value.to_text()), Some(value));
		let state = Value::Object([("files".to_string(), Value::Array(Vec::new())), ("dirs".to_string(), Value::Array(Vec::new()))].into());
		assert_eq!(state.to_text(), "{\n \"dirs\": [],\n \"files\": []\n}");
	}
}
