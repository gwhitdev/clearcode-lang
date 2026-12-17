//! Conversion between ClearCode byte spans and LSP UTF-16 positions.

use clearcode::ast::Span;
use clearcode::LineIndex;
use lsp_types::{Position, Range};

pub fn position(index: &LineIndex, offset: usize) -> Position {
    let (line, character) = index.utf16_position(offset);
    Position { line, character }
}

pub fn range(index: &LineIndex, span: Span) -> Range {
    Range { start: position(index, span.start), end: position(index, span.end) }
}

pub fn offset(index: &LineIndex, pos: Position) -> usize {
    index.offset_at_utf16(pos.line, pos.character)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_utf16_positions() {
        let text = "let s = \"😀\"\nlet t = s";
        let index = LineIndex::new(text);
        let t = text.rfind('t').unwrap();
        // `t` on line 1 is preceded by "let " (4 UTF-16 units).
        assert_eq!(position(&index, t), Position { line: 1, character: 4 });
        let quote = text.rfind('"').unwrap(); // after the emoji: 8 + 1 + 2 units
        assert_eq!(position(&index, quote), Position { line: 0, character: 11 });
        assert_eq!(offset(&index, Position { line: 0, character: 11 }), quote);
    }
}
