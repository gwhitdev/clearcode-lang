//! Source positions: syntax errors with spans, and conversion between byte
//! offsets, line/column (for messages) and UTF-16 positions (for editors).

use std::fmt;

use crate::ast::Span;

/// A syntax error at a place in the source.
#[derive(Debug, Clone, PartialEq)]
pub struct SyntaxError {
    /// What is wrong, without the position (e.g. "Expected ')', got ','").
    pub message: String,
    pub span: Span,
    /// 1-based line of `span.start`.
    pub line: usize,
    /// 1-based column of `span.start`, counted in characters.
    pub col: usize,
}

impl SyntaxError {
    pub fn new(message: impl Into<String>, span: Span, index: &LineIndex) -> Self {
        let (line, col) = index.line_col(span.start);
        SyntaxError { message: message.into(), span, line, col }
    }
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}:{}", self.message, self.line, self.col)
    }
}

impl std::error::Error for SyntaxError {}

/// Line starts of a source text, for position conversion.
#[derive(Debug, Clone)]
pub struct LineIndex {
    text: String,
    /// Byte offset where each line starts. Always begins with 0.
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut line_starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        LineIndex { text: text.to_string(), line_starts }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Clamp `offset` to the text and move it back to a character boundary.
    fn clamp(&self, offset: usize) -> usize {
        let mut o = offset.min(self.text.len());
        while !self.text.is_char_boundary(o) {
            o -= 1;
        }
        o
    }

    /// 0-based line containing `offset`.
    pub fn line_of(&self, offset: usize) -> usize {
        let o = self.clamp(offset);
        match self.line_starts.binary_search(&o) {
            Ok(line) => line,
            Err(next) => next - 1,
        }
    }

    /// 1-based (line, column) with the column counted in characters.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let o = self.clamp(offset);
        let line = self.line_of(o);
        let col = self.text[self.line_starts[line]..o].chars().count();
        (line + 1, col + 1)
    }

    /// 0-based (line, column) with the column counted in UTF-16 code units,
    /// as the Language Server Protocol requires.
    pub fn utf16_position(&self, offset: usize) -> (u32, u32) {
        let o = self.clamp(offset);
        let line = self.line_of(o);
        let col: usize = self.text[self.line_starts[line]..o].chars().map(char::len_utf16).sum();
        (line as u32, col as u32)
    }

    /// Byte offset of a 0-based UTF-16 position. Positions past the end of a
    /// line clamp to the line end; lines past the end clamp to the text end.
    pub fn offset_at_utf16(&self, line: u32, col: u32) -> usize {
        let Some(&start) = self.line_starts.get(line as usize) else {
            return self.text.len();
        };
        let end = self
            .line_starts
            .get(line as usize + 1)
            .map_or(self.text.len(), |next| next - 1);
        let mut units = 0u32;
        for (i, ch) in self.text[start..end].char_indices() {
            if units >= col {
                return start + i;
            }
            units += ch.len_utf16() as u32;
        }
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positions_count_characters_for_messages_and_utf16_for_editors() {
        let idx = LineIndex::new("ab\n😀x = 1\n");
        let x = "ab\n😀".len(); // byte offset of `x`
        assert_eq!(idx.line_col(x), (2, 2));
        assert_eq!(idx.utf16_position(x), (1, 2));
        assert_eq!(idx.offset_at_utf16(1, 2), x);
        assert_eq!(idx.offset_at_utf16(0, 99), 2);
        assert_eq!(idx.offset_at_utf16(9, 0), idx.text().len());
        assert_eq!(idx.line_col(idx.text().len()), (3, 1));
    }
}
