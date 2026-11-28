//! The local HTTP server a test's UI part sends to (`BbTest.send` in harness.js): `POST
//! /send?key=K` with the text as the body. Plain HTTP/1.1, one request per connection.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use bb_test_core::output::percent_decode;

pub struct Collector {
	pub port: u16,
	messages: Arc<Mutex<Vec<(String, String)>>>,
}

impl Collector {
	/// Starts serving on a free local port, until the process ends.
	pub fn start() -> Result<Collector, String> {
		let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("the UI collector's port: {e}"))?;
		let port = listener.local_addr().map_err(|e| e.to_string())?.port();
		let messages = Arc::new(Mutex::new(Vec::new()));
		let shared = messages.clone();
		std::thread::spawn(move || {
			for stream in listener.incoming().flatten() {
				let shared = shared.clone();
				std::thread::spawn(move || {
					let _ = serve(stream, &shared);
				});
			}
		});
		Ok(Collector { port, messages })
	}

	/// The messages received since the last call, in order.
	pub fn take(&self) -> Vec<(String, String)> {
		std::mem::take(&mut *self.messages.lock().expect("not poisoned"))
	}
}

fn serve(stream: TcpStream, messages: &Mutex<Vec<(String, String)>>) -> std::io::Result<()> {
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
	let (status, answer) = match (method, path) {
		("OPTIONS", _) => ("204 No Content", ""),
		("POST", "/send") => {
			let key = query
				.split('&')
				.find_map(|pair| pair.strip_prefix("key="))
				.map(percent_decode)
				.unwrap_or_else(|| "?".to_string());
			messages.lock().expect("not poisoned").push((key, String::from_utf8_lossy(&body).into_owned()));
			("200 OK", "ok")
		}
		("POST", "/shot") => ("500 Internal Server Error", "this runner takes no screenshots yet"),
		_ => ("404 Not Found", "no such request"),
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

	#[test]
	fn sends() {
		let collector = Collector::start().unwrap();
		let mut stream = TcpStream::connect(("127.0.0.1", collector.port)).unwrap();
		stream.write_all(b"POST /send?key=a%20b HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello").unwrap();
		let mut answer = String::new();
		stream.read_to_string(&mut answer).unwrap();
		assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
		assert_eq!(collector.take(), [("a b".to_string(), "hello".to_string())]);
		assert!(collector.take().is_empty());
	}
}
