//! The local HTTP server a test's UI part sends to (`BbTest.send` in harness.js): `POST
//! /send?key=K` with the text as the body. `POST /shot?name=N` (`BbTest.shot`) is
//! answered once the launch's screenshot `N` is written, or with why it can't be. Plain
//! HTTP/1.1, one request per connection.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use bb_test_core::output::percent_decode;

use crate::shots::Shots;

pub struct Collector {
	pub port: u16,
	messages: Arc<Mutex<Vec<(String, String)>>>,
	shots: Arc<Mutex<Option<Shots>>>,
}

impl Collector {
	/// Starts serving on a free local port, until the process ends.
	pub fn start() -> Result<Collector, String> {
		let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("the UI collector's port: {e}"))?;
		let port = listener.local_addr().map_err(|e| e.to_string())?.port();
		let messages = Arc::new(Mutex::new(Vec::new()));
		let shots = Arc::new(Mutex::new(None));
		let shared = (messages.clone(), shots.clone());
		std::thread::spawn(move || {
			for stream in listener.incoming().flatten() {
				let (messages, shots) = shared.clone();
				std::thread::spawn(move || {
					let _ = serve(stream, &messages, &shots);
				});
			}
		});
		Ok(Collector { port, messages, shots })
	}

	/// How the running launch's screenshots are taken; none when it can't take any.
	pub fn shots(&self, shots: Option<Shots>) {
		*self.shots.lock().expect("not poisoned") = shots;
	}

	/// The messages received since the last call, in order.
	pub fn take(&self) -> Vec<(String, String)> {
		std::mem::take(&mut *self.messages.lock().expect("not poisoned"))
	}
}

fn serve(stream: TcpStream, messages: &Mutex<Vec<(String, String)>>, shots: &Mutex<Option<Shots>>) -> std::io::Result<()> {
	let mut reader = BufReader::new(stream.try_clone()?);
	let mut request = String::new();
	reader.read_line(&mut request)?;
	let mut length = 0;
	loop {
		let mut header = String::new();
		if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
			break;
		}
		if let Some((name, value)) = header.split_once(':')
			&& name.eq_ignore_ascii_case("content-length")
		{
			length = value.trim().parse().unwrap_or(0);
		}
	}
	let mut body = vec![0; length];
	reader.read_exact(&mut body)?;
	let mut words = request.split_whitespace();
	let (method, target) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
	let (path, query) = target.split_once('?').unwrap_or((target, ""));
	let value = |name: &str| query.split('&').find_map(|pair| pair.strip_prefix(name)?.strip_prefix('=')).map(percent_decode);
	let (status, answer) = match (method, path) {
		("OPTIONS", _) => ("204 No Content", String::new()),
		("POST", "/send") => {
			let key = value("key").unwrap_or_else(|| "?".to_string());
			messages.lock().expect("not poisoned").push((key, String::from_utf8_lossy(&body).into_owned()));
			("200 OK", "ok".to_string())
		}
		("POST", "/shot") => {
			let name = value("name").unwrap_or_default();
			// The launch's, read now: taking one takes a while, and the lock isn't held for it.
			let launch = shots.lock().expect("not poisoned").clone();
			let taken = launch.ok_or_else(|| "this launch takes no screenshots".to_string()).and_then(|shots| shots.take(&name));
			match taken {
				Ok(file) => {
					println!("  screenshot: {}", file.display());
					("200 OK", "ok".to_string())
				}
				Err(why) => {
					println!("  no screenshot {name}: {why}");
					("500 Internal Server Error", why)
				}
			}
		}
		_ => ("404 Not Found", "no such request".to_string()),
	};
	let mut stream = stream;
	write!(
		stream,
		"HTTP/1.1 {status}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
		answer.len()
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn post(collector: &Collector, target: &str, body: &str) -> String {
		let mut stream = TcpStream::connect(("127.0.0.1", collector.port)).unwrap();
		write!(stream, "POST {target} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
		let mut answer = String::new();
		stream.read_to_string(&mut answer).unwrap();
		answer
	}

	#[test]
	fn sends() {
		let collector = Collector::start().unwrap();
		let answer = post(&collector, "/send?key=a%20b", "hello");
		assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
		assert_eq!(collector.take(), [("a b".to_string(), "hello".to_string())]);
		assert!(collector.take().is_empty());
	}

	#[test]
	fn a_screenshot_is_refused_with_the_reason() {
		let collector = Collector::start().unwrap();
		let answer = post(&collector, "/shot?name=menu", "");
		assert!(answer.starts_with("HTTP/1.1 500") && answer.ends_with("this launch takes no screenshots"), "{answer}");
		let dir = std::env::temp_dir().join(format!("bb-test-collector-{}", std::process::id()));
		collector.shots(Some(Shots { dir: dir.join("shots"), gamescope_log: dir.join("launcher.log") }));
		let answer = post(&collector, "/shot?name=menu", "");
		assert!(answer.starts_with("HTTP/1.1 500") && answer.contains("display"), "{answer}");
		assert!(collector.take().is_empty());
	}
}
