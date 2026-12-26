use oxc::allocator::Allocator;

use crate::mutants::instrument::{baseline_build, mutant_build};
use crate::mutants::source;
use crate::mutants::switch::is_name_taken;
use crate::mutants::tests::sources::{parse, sites};

const LOOP: &str = "while (a) { b(!c); }";

#[test]
fn a_file_with_a_binding_or_a_read_of_the_switch_name_is_built_as_it_is() {
    for declaration in [
        "const __tsmutant = 1;",
        "__tsmutant.active;",
        "x = { __tsmutant };",
        "function f({ y: __tsmutant }) {}",
        "x = class __tsmutant {};",
        "try {} catch (__tsmutant) {}",
        "import { y as __tsmutant } from 'z';",
        "import __tsmutant = require('z');",
        "enum __tsmutant { A }",
        "namespace __tsmutant { export const y = 1; }",
        "const __tsmutan\\u0074 = 1;",
    ] {
        let arena = Allocator::default();
        let text = format!("{declaration} {LOOP}");
        let original = parse(&arena, &text);
        assert!(is_name_taken(&original), "{declaration}");
        let table = sites(&arena, &original);
        assert!(table.mutants.is_empty(), "{declaration}");
        for build in [mutant_build, baseline_build] {
            let build = build(&arena, &original, &table);
            assert_eq!(source::print(&build), source::print(&original));
        }
    }
}

#[test]
fn a_property_with_the_switch_name_does_not_hide_the_switch() {
    let arena = Allocator::default();
    let text = format!("x.__tsmutant = {{ __tsmutant: 1 }}; {LOOP}");
    let original = parse(&arena, &text);
    assert!(!is_name_taken(&original));
    assert!(!sites(&arena, &original).mutants.is_empty());
}
