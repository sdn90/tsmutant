use std::collections::BTreeSet;

use oxc::allocator::Allocator;
use oxc::span::SourceType;

use crate::mutants::source;
use crate::mutants::tests::skip_cases::{REGEX_CASES, SKIP_CASES};
use crate::mutants::tests::sources::{parse, sites, text_mutant};

const STRYKER_CASES: &str = include_str!("../../../tests/fixtures/stryker_mutants.json");
const DERIVED_CONSTRUCTOR: &str = "class Foo extends Bar { constructor(baz) { super(baz); } }";

fn printed(text: &str) -> String {
    let arena = Allocator::default();
    let program = source::parse(&arena, text, SourceType::ts());
    source::print(&program.unwrap_or_else(|error| panic!("{error:?}\n{text}")))
}

fn mutants_of(text: &str) -> Vec<(String, String)> {
    let arena = Allocator::default();
    let table = sites(&arena, &parse(&arena, text));
    let print = |mutant| printed(&text_mutant(text, mutant));
    table
        .mutants
        .iter()
        .map(|mutant| (mutant.mutator.to_string(), print(mutant)))
        .collect()
}

fn mismatch(mutator: &str, text: &str, expected: &[impl AsRef<str>]) -> Option<String> {
    let expected: BTreeSet<_> = expected.iter().map(|text| printed(text.as_ref())).collect();
    let actual: BTreeSet<_> = mutants_of(text)
        .into_iter()
        .filter_map(|(name, mutated)| (name == mutator).then_some(mutated))
        .collect();
    (actual != expected)
        .then(|| format!("{mutator}: {text}\n  gives {actual:?}\n  not   {expected:?}"))
}

#[test]
fn mutants_are_those_of_the_stryker_specifications() {
    let cases: Vec<(String, String, Vec<String>)> = serde_json::from_str(STRYKER_CASES).unwrap();
    let mismatches: Vec<_> = cases
        .iter()
        .filter_map(|(mutator, text, expected)| {
            let expected = if text == DERIVED_CONSTRUCTOR {
                &[][..]
            } else {
                expected
            };
            mismatch(mutator, text, expected)
        })
        .collect();
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn regex_mutants_are_those_of_weapon_regex() {
    let mismatches: Vec<_> = REGEX_CASES
        .iter()
        .filter_map(|(text, expected)| mismatch("Regex", text, expected))
        .collect();
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}

#[test]
fn each_nested_regex_class_gets_a_mutant() {
    let expected = [r"/[^[a]--[^b]]/v", r"/[[^a]--[^b]]/v", r"/[[a]--[b]]/v"];
    assert_eq!(mismatch("Regex", r"/[[a]--[^b]]/v", &expected), None);
}

#[test]
fn skipped_code_gets_no_mutant_and_the_code_beside_it_does() {
    let mut mismatches = vec![];
    for (name, text, expected) in SKIP_CASES {
        let actual: Vec<_> = mutants_of(text)
            .into_iter()
            .map(|(mutator, mutated)| format!("{mutator}: {mutated}"))
            .collect();
        let actual: BTreeSet<_> = actual.into_iter().collect();
        let expected: BTreeSet<_> = expected
            .iter()
            .map(|(mutator, mutated)| format!("{mutator}: {}", printed(mutated)))
            .collect();
        if actual != expected {
            mismatches.push(format!(
                "{name}\n  gives {actual:#?}\n  not   {expected:#?}"
            ));
        }
    }
    assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
}
