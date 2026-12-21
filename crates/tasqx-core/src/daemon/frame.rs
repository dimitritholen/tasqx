//! Reading one request line, up to a limit.

use std::io::{self, BufRead};

/// Hard cap on a single request frame (bytes up to and including the newline).
/// A client that streams bytes without ever sending `\n` can otherwise force the
/// daemon to buffer unbounded input. 1 MiB is far larger than any real envelope.
pub(super) const MAX_FRAME_BYTES: usize = 1 << 20;

/// Read one newline-terminated frame into `buf`, but refuse to buffer more than
/// `max` bytes for a single frame (returns `InvalidData` past the cap instead of
/// growing memory unbounded for a client that never sends `\n`). Returns the
/// number of bytes read (0 on EOF), mirroring `BufRead::read_line`.
pub(super) fn read_frame_capped<R: BufRead>(
    reader: &mut R,
    bytes: &mut Vec<u8>,
    buf: &mut String,
    max: usize,
) -> io::Result<usize> {
    buf.clear();
    loop {
        let available = match reader.fill_buf() {
            Ok(b) => b,
            Err(ref e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if available.is_empty() {
            let len = bytes.len();
            buf.push_str(&String::from_utf8_lossy(bytes));
            bytes.clear();
            return Ok(len);
        }
        if let Some(i) = available.iter().position(|&b| b == b'\n') {
            if bytes.len() + i + 1 > max {
                reader.consume(i + 1);
                bytes.clear();
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "request frame exceeds limit",
                ));
            }
            bytes.extend_from_slice(&available[..=i]);
            reader.consume(i + 1);
            let len = bytes.len();
            buf.push_str(&String::from_utf8_lossy(bytes));
            bytes.clear();
            return Ok(len);
        }
        if bytes.len() + available.len() > max {
            let n = available.len();
            reader.consume(n);
            bytes.clear();
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request frame exceeds limit",
            ));
        }
        let n = available.len();
        bytes.extend_from_slice(available);
        reader.consume(n);
    }
}

#[cfg(test)]
mod tests;
