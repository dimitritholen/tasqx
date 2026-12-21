//! The writer that sends the 16 basic colours as the codes every terminal knows.

use std::io;

/// The terminal's writer, sending the 16 basic colours as the basic SGR codes.
///
/// crossterm writes every indexed colour as `38;5;n` or `48;5;n`, the 16
/// basic ones included. A terminal that speaks only the basic codes (30–37,
/// 90–97, 40–47, 100–107) drops those, and on a 16-colour terminal that is
/// every colour a screen draws, the ground slate paints among them (D301).
/// Indices 0 to 15 mean the same colours in both forms, so the rewrite is
/// safe at every depth; nothing else is touched. A sequence split across two
/// writes is held until its final byte arrives. Plain text, which crossterm
/// writes one cell at a time, goes straight through without a copy, and a
/// writer that is `off` (any other depth) passes every byte as it is.
pub(crate) struct BasicSgr<W: io::Write> {
    inner: W,
    on: bool,
    /// An escape sequence begun and not yet ended.
    pending: Vec<u8>,
}

impl<W: io::Write> BasicSgr<W> {
    pub(crate) fn new(inner: W) -> Self {
        BasicSgr {
            inner,
            on: true,
            pending: Vec::new(),
        }
    }

    /// A writer for a terminal with more than 16 colours: no rewrite.
    pub(crate) fn off(inner: W) -> Self {
        BasicSgr {
            on: false,
            ..BasicSgr::new(inner)
        }
    }

    #[cfg(test)]
    pub(crate) fn into_inner(self) -> W {
        self.inner
    }
}

impl<W: io::Write> io::Write for BasicSgr<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if !self.on || (self.pending.is_empty() && !buf.contains(&0x1b)) {
            self.inner.write_all(buf)?;
            return Ok(buf.len());
        }
        // `plain` is where the run of bytes passed on as they are begins.
        let mut plain = 0;
        for (i, &b) in buf.iter().enumerate() {
            if self.pending.is_empty() {
                if b == 0x1b {
                    self.inner.write_all(&buf[plain..i])?;
                    self.pending.push(b);
                }
                continue;
            }
            self.pending.push(b);
            let csi = self.pending[1] == b'[';
            if !csi || (self.pending.len() > 2 && !(b.is_ascii_digit() || b == b';')) {
                // Not a CSI, or one with more than SGR's digits: its end, or
                // something this does not read, either way passed on whole.
                if csi && b == b'm' && indexed(&self.pending) {
                    self.inner.write_all(&basic_sgr(&self.pending))?;
                } else {
                    self.inner.write_all(&self.pending)?;
                }
                self.pending.clear();
                plain = i + 1;
            }
        }
        if self.pending.is_empty() {
            self.inner.write_all(&buf[plain..])?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// Whether an SGR sequence names an indexed colour, the only kind
/// [`basic_sgr`] rewrites.
fn indexed(seq: &[u8]) -> bool {
    seq.windows(5).any(|w| w == b"38;5;" || w == b"48;5;")
}

/// `ESC [ … m` with each `38;5;n` and `48;5;n` below 16 as its basic code.
fn basic_sgr(seq: &[u8]) -> Vec<u8> {
    let params = String::from_utf8_lossy(&seq[2..seq.len() - 1]).into_owned();
    let parts: Vec<&str> = params.split(';').collect();
    let mut out: Vec<String> = Vec::with_capacity(parts.len());
    let mut i = 0;
    while i < parts.len() {
        let colour = matches!(parts[i], "38" | "48");
        match (colour, parts.get(i + 1).copied()) {
            (true, Some("5")) => {
                let n = parts.get(i + 2).and_then(|n| n.parse::<u8>().ok());
                match n {
                    Some(n) if n < 16 => {
                        let base = if parts[i] == "38" { 30 } else { 40 };
                        out.push(if n < 8 { base + n } else { base + 60 + n - 8 }.to_string());
                    }
                    _ => out.extend(
                        parts[i..(i + 3).min(parts.len())]
                            .iter()
                            .map(|p| p.to_string()),
                    ),
                }
                i += 3;
            }
            // A truecolor colour is five parameters; its channels are numbers
            // this must not read as codes of their own.
            (true, Some("2")) => {
                out.extend(
                    parts[i..(i + 5).min(parts.len())]
                        .iter()
                        .map(|p| p.to_string()),
                );
                i += 5;
            }
            _ => {
                out.push(parts[i].to_string());
                i += 1;
            }
        }
    }
    let mut v = b"\x1b[".to_vec();
    v.extend(out.join(";").into_bytes());
    v.push(b'm');
    v
}

#[cfg(test)]
mod tests;
