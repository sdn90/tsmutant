use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Position {
    pub line: usize,
    pub column: usize,
}

pub struct SourceLines<'t> {
    text: &'t str,
    starts: Vec<usize>,
}

impl<'t> SourceLines<'t> {
    pub fn new(text: &'t str) -> Self {
        let after_breaks = text.match_indices('\n').map(|(index, _)| index + 1);
        Self {
            text,
            starts: [0].into_iter().chain(after_breaks).collect(),
        }
    }

    pub fn line(&self, byte: u32) -> usize {
        self.starts.partition_point(|&start| start <= byte as usize)
    }

    pub fn position(&self, byte: u32) -> Position {
        let line = self.line(byte);
        let byte = byte as usize;
        let before = &self.text[self.starts[line - 1]..byte];
        Position {
            line,
            column: before.encode_utf16().count() + 1,
        }
    }
}
