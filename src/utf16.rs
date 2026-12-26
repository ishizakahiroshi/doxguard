//! A second reading of UTF-8 valid content as UTF-16 without a byte order mark.
//!
//! Hiragana in UTF-16 is made of bytes that are also ASCII (`あ` is `B0`), so such
//! a file passes as text in which no Japanese term can match.

use std::ops::Range;

/// Decides, from the lines of a file, whether a second reading is worth it.
#[derive(Default)]
pub(crate) struct Utf16Hint {
    /// Any ASCII character or line end in UTF-16 has a NUL byte.
    nul: bool,
    /// The first line with content pairs every byte with `0x30`, as kana do.
    kana: bool,
    started: bool,
}

impl Utf16Hint {
    pub(crate) fn see(&mut self, line: &str) {
        self.nul = self.nul || line.contains('\0');
        if !self.started && !line.is_empty() {
            self.started = true;
            let bytes = line.as_bytes();
            let all = |first: usize| bytes.iter().skip(first).step_by(2).all(|b| *b == b'0');
            self.kana = bytes.len() >= 2 && (all(0) || all(1));
        }
    }

    pub(crate) fn wants_utf16(&self) -> bool {
        self.nul || self.kana
    }

    /// Whether a decoded line may be reported. Without a NUL byte only text that is
    /// all kana and Japanese punctuation counts; ASCII digits can look like the rest.
    pub(crate) fn accepts(&self, text: &str) -> bool {
        self.nul || text.chars().all(|c| matches!(c, '\u{3000}'..='\u{30ff}'))
    }
}

pub(crate) struct Utf16Line {
    /// Line number in the decoded text, as an editor shows it.
    pub(crate) number: usize,
    /// The lines this one covers when the file is split at each `0x0A` byte, as Git does.
    pub(crate) git_lines: Range<usize>,
    pub(crate) text: String,
}

/// Splits bytes, fed in pieces of any size, into lines of UTF-16 text.
pub(crate) struct Utf16Lines {
    big_endian: bool,
    first_byte: Option<u8>,
    units: Vec<u16>,
    number: usize,
    /// Git's line of the next byte, and of the byte pair being read.
    git_line: usize,
    git_pair: usize,
    git_start: usize,
}

impl Utf16Lines {
    pub(crate) fn new(big_endian: bool) -> Self {
        Self {
            big_endian,
            first_byte: None,
            units: Vec::new(),
            number: 1,
            git_line: 1,
            git_pair: 1,
            git_start: 1,
        }
    }

    pub(crate) fn feed(&mut self, bytes: &[u8], on_line: &mut dyn FnMut(Utf16Line)) {
        for &byte in bytes {
            if let Some(first) = self.first_byte.take() {
                let unit = if self.big_endian {
                    u16::from_be_bytes([first, byte])
                } else {
                    u16::from_le_bytes([first, byte])
                };
                if unit == u16::from(b'\n') {
                    self.end_line(on_line);
                    self.git_line += usize::from(byte == b'\n');
                    self.git_start = self.git_line;
                    continue;
                }
                self.units.push(unit);
            } else {
                self.first_byte = Some(byte);
                self.git_pair = self.git_line;
            }
            self.git_line += usize::from(byte == b'\n');
        }
    }

    pub(crate) fn finish(&mut self, on_line: &mut dyn FnMut(Utf16Line)) {
        if !self.units.is_empty() {
            self.end_line(on_line);
        }
    }

    fn end_line(&mut self, on_line: &mut dyn FnMut(Utf16Line)) {
        if self.units.last() == Some(&u16::from(b'\r')) {
            self.units.pop();
        }
        on_line(Utf16Line {
            number: self.number,
            git_lines: self.git_start..self.git_pair + 1,
            text: String::from_utf16_lossy(&self.units),
        });
        self.units.clear();
        self.number += 1;
    }
}

/// The lines of in-memory content in the byte order that has `matched` on line
/// `number`. `None` when the content itself has it there, or neither order does.
pub(crate) fn lines_with(content: &str, number: usize, matched: &str) -> Option<Vec<Utf16Line>> {
    let index = number.checked_sub(1)?;
    if content
        .lines()
        .nth(index)
        .is_some_and(|line| line.contains(matched))
    {
        return None;
    }
    [false, true].into_iter().find_map(|big_endian| {
        let mut lines = Vec::new();
        let mut reader = Utf16Lines::new(big_endian);
        reader.feed(content.as_bytes(), &mut |line| lines.push(line));
        reader.finish(&mut |line| lines.push(line));
        lines
            .get(index)
            .is_some_and(|line| line.text.contains(matched))
            .then_some(lines)
    })
}

#[cfg(test)]
mod tests {
    use super::Utf16Lines;

    #[test]
    fn lines_and_their_git_lines_do_not_depend_on_how_bytes_arrive() {
        // `上` and `《` hold a 0x0A byte that is not a line end.
        let text = "あい\n上《う\r\n\nえ😀";
        for big_endian in [false, true] {
            let bytes: Vec<u8> = text
                .encode_utf16()
                .flat_map(|unit| {
                    if big_endian {
                        unit.to_be_bytes()
                    } else {
                        unit.to_le_bytes()
                    }
                })
                .collect();
            for size in [1, 2, 3, bytes.len()] {
                let mut lines = Vec::new();
                let mut reader = Utf16Lines::new(big_endian);
                for piece in bytes.chunks(size) {
                    reader.feed(piece, &mut |line| lines.push(line));
                }
                reader.finish(&mut |line| lines.push(line));
                let found: Vec<_> = lines
                    .iter()
                    .map(|line| (line.number, line.git_lines.clone(), line.text.as_str()))
                    .collect();
                assert_eq!(
                    found,
                    [
                        (1, 1..2, "あい"),
                        (2, 2..5, "上《う"),
                        (3, 5..6, ""),
                        (4, 6..7, "え😀"),
                    ],
                    "big endian {big_endian}, pieces of {size}"
                );
            }
        }
    }
}
