use oxc::allocator::Allocator;

use crate::mutants::reference::reference_mutant;
use crate::mutants::tests::reshaping::equal_as_printed;
use crate::mutants::tests::sources::{parse, sites, text_mutant, try_parse};

const NO_SEMICOLONS: &str = r"'use strict'
n++
let a = 0
n++
a.trim().b = c
!(d, e)
![d].f
!`g`.h
~{}.i
const j = function () {}
n--
if (k) l = m
n++
if (k) { l } else l = m
a < b
for (const o of p) q(o)
n++
while (k) l()
r()
do { l() } while (k)
r()
do l(); while (k)
n++
s: t
n++
{ n = u }
n++
function v() {
  'loose'
  n++
  w()
  return x
}
n++
class y {}
r()
switch (z) { case 1: a
n++
}
r()
try { a } finally { b }
r()
type A = B
n++
interface C {}
n++
enum D { E }
n++
export const f = g
n++
export function h() {}
n++
export { a }
r()
import i from 'i'
r()
for (;;) j()
{ k }
throw new Error(l)
";

pub fn differences_from_references(text: &str) -> (usize, Vec<String>) {
    let arena = Allocator::default();
    let original = parse(&arena, text);
    let table = sites(&arena, &original);
    let mut failures = vec![];
    for mutant in &table.mutants {
        let scratch = Allocator::default();
        let mutated = text_mutant(text, mutant);
        let reference = reference_mutant(&arena, &original, &table, mutant.id).unwrap();
        match try_parse(&scratch, &mutated) {
            Ok(mutated) if equal_as_printed(&mutated, &reference) => {}
            Ok(_) => failures.push(format!("the text gives another tree for {mutant:?}")),
            Err(error) => failures.push(format!("{error} for {mutant:?}")),
        }
    }
    (table.mutants.len(), failures)
}

#[test]
fn reported_text_in_a_file_with_no_semicolons_equals_the_reference() {
    let (mutants, failures) = differences_from_references(NO_SEMICOLONS);
    assert!(mutants > 40, "{mutants}");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn reported_text_closes_a_statement_only_when_it_is_open() {
    let arena = Allocator::default();
    let texts = |text| {
        let table = sites(&arena, &parse(&arena, text));
        let texts = table.mutants.into_iter().map(|mutant| mutant.replacement);
        texts.collect::<Vec<_>>()
    };
    assert_eq!(texts("n++; a = b; n++"), ["n--", "n--"]);
    assert_eq!(texts("a = b\nn++"), [";(n--)"]);
    assert_eq!(texts("a = b\nc()"), [";;"]);
    assert_eq!(texts("a = b\nc = n++"), ["n--"]);
}
