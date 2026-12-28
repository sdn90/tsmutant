mod formats;
mod score;
mod summary;

use crate::report::position::{Position, SourceLines};

#[test]
fn positions_start_at_one_and_count_utf_16_units() {
    let text = "a\r\n/* é😀 */ b\n";
    let lines = SourceLines::new(text);
    let at = |needle: char| {
        let byte = u32::try_from(text.find(needle).unwrap()).unwrap();
        let Position { line, column } = lines.position(byte);
        (line, column)
    };
    assert_eq!(at('a'), (1, 1));
    assert_eq!(at('/'), (2, 1));
    assert_eq!(at('b'), (2, 11));
    let end = lines.position(u32::try_from(text.len()).unwrap());
    assert_eq!((end.line, end.column), (3, 1));
}
