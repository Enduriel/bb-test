//! Writing a zip archive of stored (uncompressed) files: what the harness mod needs. Both
//! engines read stored entries.

/// A zip archive of `files` (name, content), in order, without folder entries.
pub fn stored(files: &[(String, Vec<u8>)]) -> Vec<u8> {
	let mut out = Vec::new();
	let mut central = Vec::new();
	for (name, data) in files {
		let offset = out.len() as u32;
		let crc = crc32(data);
		let size = data.len() as u32;
		// Local file header: version 2.0, no flags, stored, a fixed DOS time (1980-01-01).
		out.extend(0x0403_4b50u32.to_le_bytes());
		header_fields(&mut out, crc, size, name);
		out.extend(name.as_bytes());
		out.extend(data);
		// Central directory record.
		central.extend(0x0201_4b50u32.to_le_bytes());
		central.extend(20u16.to_le_bytes());
		header_fields(&mut central, crc, size, name);
		central.extend(0u16.to_le_bytes()); // comment length
		central.extend(0u16.to_le_bytes()); // disk number
		central.extend(0u16.to_le_bytes()); // internal attributes
		central.extend(0u32.to_le_bytes()); // external attributes
		central.extend(offset.to_le_bytes());
		central.extend(name.as_bytes());
	}
	let central_offset = out.len() as u32;
	let central_size = central.len() as u32;
	out.extend(central);
	out.extend(0x0605_4b50u32.to_le_bytes());
	out.extend(0u16.to_le_bytes());
	out.extend(0u16.to_le_bytes());
	out.extend((files.len() as u16).to_le_bytes());
	out.extend((files.len() as u16).to_le_bytes());
	out.extend(central_size.to_le_bytes());
	out.extend(central_offset.to_le_bytes());
	out.extend(0u16.to_le_bytes());
	out
}

/// The fields local and central headers share, from "version needed" to "extra length".
fn header_fields(out: &mut Vec<u8>, crc: u32, size: u32, name: &str) {
	out.extend(20u16.to_le_bytes()); // version needed
	out.extend(0u16.to_le_bytes()); // flags
	out.extend(0u16.to_le_bytes()); // stored
	out.extend(0u16.to_le_bytes()); // time
	out.extend(0x0021u16.to_le_bytes()); // date: 1980-01-01
	out.extend(crc.to_le_bytes());
	out.extend(size.to_le_bytes());
	out.extend(size.to_le_bytes());
	out.extend((name.len() as u16).to_le_bytes());
	out.extend(0u16.to_le_bytes()); // extra length
}

/// CRC-32 (IEEE), as zip uses.
fn crc32(data: &[u8]) -> u32 {
	let mut crc = !0u32;
	for &byte in data {
		crc ^= byte as u32;
		for _ in 0..8 {
			crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
		}
	}
	!crc
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn crc() {
		assert_eq!(crc32(b""), 0);
		assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
	}

	#[test]
	fn layout() {
		let zip = stored(&[("a/b.nut".to_string(), b"hi".to_vec()), ("c".to_string(), Vec::new())]);
		assert_eq!(&zip[..4], b"PK\x03\x04");
		assert_eq!(&zip[30..37], b"a/b.nut");
		assert_eq!(&zip[37..39], b"hi");
		let end = &zip[zip.len() - 22..];
		assert_eq!(&end[..4], b"PK\x05\x06");
		assert_eq!(u16::from_le_bytes([end[10], end[11]]), 2);
		let central_offset = u32::from_le_bytes([end[16], end[17], end[18], end[19]]) as usize;
		assert_eq!(&zip[central_offset..central_offset + 4], b"PK\x01\x02");
	}
}
