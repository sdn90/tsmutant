use std::path::Path;

use oxc::allocator::Allocator;
use oxc::span::SourceType;

use crate::modules::javascript::{UnusedImports, strip_types};
use crate::modules::specifiers::{ModuleReferences, module_references};
use crate::mutants::source;

fn references(text: &str) -> ModuleReferences {
    let allocator = Allocator::default();
    let mut program = source::parse(&allocator, text, SourceType::ts()).unwrap();
    let path = Path::new("/a.ts");
    let scoping = strip_types(&allocator, path, UnusedImports::Remove, &mut program).unwrap();
    module_references(&program, &scoping)
}

fn specifiers_and_computed(text: &str) -> (Vec<String>, bool) {
    let found = references(text);
    (found.specifiers, found.has_computed_import)
}

#[test]
fn a_global_require_of_a_literal_is_a_dependency() {
    let text = "import 'a';
        const fs = require('node:fs');
        const load = () => (require as any)('./a.json').b(require?.('c'));";
    let (mut specifiers, is_computed) = specifiers_and_computed(text);
    specifiers.sort();
    assert_eq!(specifiers, ["./a.json", "a", "c", "node:fs"]);
    assert!(!is_computed);
}

#[test]
fn a_global_require_without_one_literal_is_a_computed_import() {
    for call in [
        "require(x)",
        "require(`./${x}`)",
        "require()",
        "require(...x)",
        "require('a', x)",
    ] {
        let text = format!("export const load = (x) => {call};");
        assert_eq!(specifiers_and_computed(&text), (vec![], true), "{call}");
    }
}

#[test]
fn a_local_require_and_a_method_named_require_load_nothing() {
    for text in [
        "const require = (x) => x; require('x'); require(1);",
        "export const f = (require) => require('x');",
        "loader.require('x'); require.resolve('x');",
    ] {
        assert_eq!(specifiers_and_computed(text), (vec![], false), "{text}");
    }
    let imported = "import { require } from './loader'; require('x');";
    assert_eq!(
        specifiers_and_computed(imported),
        (vec!["./loader".into()], false)
    );
}

#[test]
fn a_local_require_does_not_hide_the_global_one_of_another_scope() {
    let text = "{ const require = (x) => x; require('local'); } require('global');";
    assert_eq!(
        specifiers_and_computed(text),
        (vec!["global".into()], false)
    );
}

#[test]
fn unbound_require_resolve_marks_name_that_reaches_outside() {
    let unbound = references("export const p = require.resolve('vitest/package.json');");
    assert_eq!(unbound.name_that_reaches_outside, Some("require.resolve"));

    let shadowed =
        references("const require = { resolve: (x: string) => x }; require.resolve('x');");
    assert_eq!(shadowed.name_that_reaches_outside, None);
}
