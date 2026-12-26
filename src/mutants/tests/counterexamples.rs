use oxc::allocator::Allocator;

use super::node::{Fixture, Mode, compare_builds};
use super::reshaping::equal_as_printed;
use super::sources::{parse, sites, text_mutant};
use crate::mutants::reference::reference_mutant;
use crate::mutants::source;

fn check_builds(mode: Mode, source: &str, input: &str) {
    let fixture = Fixture {
        name: source,
        mode,
        source: source.into(),
        inputs: vec![input.into()],
    };
    let reports = compare_builds(&[fixture]);
    let violations = &reports[0].violations;
    assert!(violations.is_empty(), "{}", violations.join("\n\n"));
}

#[test]
fn ambient_getter_read_is_observable() {
    check_builds(
        Mode::Strict,
        "declare const featureEnabled: boolean; input(() => { if (featureEnabled) log(1) })",
        r"run => {
            Object.defineProperty(globalThis, 'featureEnabled', {
                configurable: true,
                get() { log('read'); return true }
            });
            try { run() } finally { delete globalThis.featureEnabled }
        }",
    );
}

#[test]
fn signed_zero_survives_an_object_is_stub() {
    check_builds(
        Mode::Strict,
        "log(input(() => -0 + 0))",
        r"run => {
            const saved = Object.is;
            try {
                Object.is = (a, b) => a === b;
                return run();
            } finally { Object.is = saved }
        }",
    );
}

#[test]
fn records_survive_stubs_of_collection_methods() {
    check_builds(
        Mode::Strict,
        "input(() => { const x = 0; if (x === 0) log(x < 1, x + 1); for (const y of [1]) log(y) })",
        r"run => {
            const stubs = [
                [Set.prototype, 'has'], [Map.prototype, 'get'], [Map.prototype, 'set'],
                [Array.prototype, 'flatMap'], [globalThis, 'Boolean'],
            ];
            const saved = stubs.map(([owner, name]) => owner[name]);
            const throws = () => { throw new Error('stub') };
            for (const [owner, name] of stubs) owner[name] = throws;
            try { return run() } finally { stubs.forEach(([owner, name], index) => { owner[name] = saved[index] }) }
        }",
    );
}

#[test]
fn switch_cases_share_bindings_with_direct_eval() {
    check_builds(
        Mode::Strict,
        r"const x = 2;
        try {
            switch (0) {
                case 0: log(eval('x')); break;
                case 1: const x = 3;
            }
        } catch (error) { log(error.name) }",
        "undefined",
    );
}

#[test]
fn inactive_delete_arm_compiles_in_strict_mode() {
    check_builds(Mode::Strict, "const s = 'ok'; delete s.trim()", "undefined");
}

#[test]
fn switch_binding_avoids_parameter_capture() {
    check_builds(
        Mode::Strict,
        "function f(__tsmutant) { return 3 } log(f(null))",
        "undefined",
    );
}

#[test]
fn typeof_preserves_an_unbound_reference_after_method_removal() {
    check_builds(
        Mode::Strict,
        "declare const BUILD_ID: string; try { log(typeof BUILD_ID.trim()) } catch { log(0) }",
        "undefined",
    );
}

#[test]
fn cast_preserves_inferred_name_after_unary_removal() {
    check_builds(
        Mode::Strict,
        "const f = ~(function() {} as any); log((f as any).name)",
        "undefined",
    );
}

#[test]
fn with_getter_can_shadow_a_local() {
    check_builds(
        Mode::Sloppy,
        "const x = 0; with ({ get x() { log('read'); return 1 } }) if (x) log(1)",
        "undefined",
    );
}

#[test]
fn reported_update_starts_a_new_statement() {
    let text = "let n = 0\nn++";
    let arena = Allocator::default();
    let original = parse(&arena, text);
    let table = sites(&arena, &original);
    let [update] = table.mutants.as_slice() else {
        panic!("expected one update mutant, got {:?}", table.mutants);
    };
    let reference = reference_mutant(&arena, &original, &table, update.id).unwrap();
    let reported = text_mutant(text, update);
    assert!(
        equal_as_printed(&parse(&arena, &reported), &reference),
        "reported {reported}\nexpected {}",
        source::print(&reference)
    );
}

#[test]
fn declared_field_has_no_runtime_key() {
    let arena = Allocator::default();
    let original = parse(&arena, "class RecordId { declare [`id`]: string }");
    let table = sites(&arena, &original);
    assert!(table.mutants.is_empty(), "{:?}", table.mutants);
}

#[test]
fn a_function_inside_with_reads_names_of_its_object() {
    check_builds(
        Mode::Sloppy,
        "const x = 0; with ({ get x() { log('read'); return 1 } }) (() => { if (x) log(1) })()",
        "undefined",
    );
}

#[test]
fn a_nested_direct_eval_reads_the_scopes_around_it() {
    check_builds(
        Mode::Strict,
        r"const x = 2;
        try {
            switch (0) {
                case 0: log((() => eval('x'))()); break;
                case 1: const x = 3;
            }
        } catch (error) { log(error.name) }",
        "undefined",
    );
}
