use std::collections::BTreeMap;
use std::path::Path;

use oxc::span::SourceType;

use crate::modules::manifest::ModuleId;
use crate::modules::numbering::{MutatedSource, NumberedMutants, number_mutants};

const TWO_MUTANTS: &str = "export const a = true, b = 'text';";
const NO_MUTANTS: &str = "export const c = 1;";

fn number(sources: &[(&str, &'static str)]) -> NumberedMutants {
    let sources: BTreeMap<_, _> = sources
        .iter()
        .map(|&(path, text)| {
            let source_type = SourceType::ts();
            (id(path), MutatedSource { source_type, text })
        })
        .collect();
    number_mutants(&sources).unwrap()
}

fn id(path: &str) -> ModuleId {
    ModuleId::from_path(Path::new(path)).unwrap()
}

fn range(numbered: &NumberedMutants, path: &str) -> Option<(u32, u32)> {
    let range = numbered.ranges.get(&id(path))?;
    Some((range.first.get(), range.count.get()))
}

#[test]
fn numbers_start_at_one_and_follow_the_module_path_order() {
    let numbered = number(&[
        ("/p/z.ts", TWO_MUTANTS),
        ("/p/a/b.ts", TWO_MUTANTS),
        ("/p/a-b.ts", TWO_MUTANTS),
        ("/p/none.ts", NO_MUTANTS),
    ]);
    assert_eq!(range(&numbered, "/p/a-b.ts"), Some((1, 2)));
    assert_eq!(range(&numbered, "/p/a/b.ts"), Some((3, 2)));
    assert_eq!(range(&numbered, "/p/none.ts"), None);
    assert_eq!(range(&numbered, "/p/z.ts"), Some((5, 2)));
    let listed: Vec<_> = numbered
        .records
        .iter()
        .map(|record| (record.id.get(), record.module.clone()))
        .collect();
    let expected = [
        (1, "/p/a-b.ts"),
        (2, "/p/a-b.ts"),
        (3, "/p/a/b.ts"),
        (4, "/p/a/b.ts"),
        (5, "/p/z.ts"),
        (6, "/p/z.ts"),
    ];
    assert_eq!(listed, expected.map(|(number, path)| (number, id(path))));
}

#[test]
fn a_record_points_at_the_bytes_that_its_replacement_replaces() {
    let text = "/* é */ export const a = true;";
    let numbered = number(&[("/p/a.ts", text)]);
    let [record] = numbered.records.as_slice() else {
        panic!("one mutant")
    };
    let replaced = &text[record.start_byte as usize..record.end_byte as usize];
    assert_eq!((replaced, record.replacement.as_str()), ("true", "false"));
    assert_eq!(record.mutator, "BooleanLiteral");
}
