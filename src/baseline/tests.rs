use std::collections::BTreeMap;
use std::num::NonZeroU32;

use serde_json::{Value, json};

use crate::baseline::cost::milliseconds;
use crate::baseline::coverage::{apply_reaching_only, coverage_by_mutant, load_observed_mutants};
use crate::baseline::file::MeasuredFile;
use crate::baseline::imports::{MutantsInImports, mutants_in_imports};
use crate::baseline::run::{CompletedRun, ExclusionReason};
use crate::baseline::time_sensitivity::TimeSensitivity;
use crate::modules::manifest::{Manifest, MutantRange};
use crate::mutants::id::MutantId;
use crate::suite::file::{TestFileId, TestName};
use crate::verdict::{Coverage, CoveringSet, NeededFiles};
use crate::workers::protocol::{BaselineReply, Reach};

const FIRST: TestFileId = TestFileId(0);
const SECOND: TestFileId = TestFileId(1);

fn mutant(number: u32) -> MutantId {
    MutantId(NonZeroU32::new(number).unwrap())
}

pub fn passed(id: &str, reached: &[u32], differing: &[u32]) -> Value {
    json!({
        "id": id, "outcome": "passed", "wallMs": 1,
        "reached": reached, "differing": differing, "steps": 0, "evaluations": 0, "timers": 0, "isTimeSensitive": false,
    })
}

pub fn failed(id: &str, failed_in: &str, reached: &[u32]) -> Value {
    json!({
        "id": id, "outcome": "failed", "failedIn": failed_in, "message": "no", "wallMs": 1,
        "reached": reached, "differing": reached, "steps": 0, "evaluations": 0, "timers": 0, "isTimeSensitive": false,
    })
}

fn outside(reached: &[u32], differing: &[u32]) -> Value {
    json!({ "reached": reached, "differing": differing, "steps": 0, "evaluations": 0, "timers": 0, "isTimeSensitive": false })
}

fn completed(tests: &[Value], outside_tests: &Value) -> Value {
    json!({
        "kind": "completed", "tests": tests, "outsideTests": outside_tests,
        "concurrentGroups": [], "fileErrors": [],
    })
}

pub fn reply(outcome: &Value, load_ms: f64, wall_ms: f64) -> BaselineReply {
    serde_json::from_value(json!({
        "request": 1, "outcome": outcome, "cpuMs": 0, "idleMs": 0,
        "loadMs": load_ms, "wallMs": wall_ms,
        "process": { "kind": "clean" },
    }))
    .unwrap()
}

pub fn run_of(tests: &[Value], outside_tests: &Value) -> CompletedRun {
    CompletedRun::from_reply(reply(&completed(tests, outside_tests), 0.0, 0.0)).unwrap()
}

fn repeatable(tests: &[Value], outside_tests: &Value) -> MeasuredFile {
    let run = run_of(tests, outside_tests);
    MeasuredFile::from_two_runs(run.clone(), &run).unwrap()
}

fn coverage(
    count: u32,
    imports: &MutantsInImports,
    files: impl IntoIterator<Item = (TestFileId, MeasuredFile)>,
) -> Vec<Coverage> {
    let measured = files.into_iter().collect();
    coverage_by_mutant((1..=count).map(mutant), imports, &measured)
        .into_values()
        .collect()
}

fn needed(files: impl IntoIterator<Item = (TestFileId, CoveringSet)>) -> Coverage {
    Coverage::Needed(NeededFiles::new(files.into_iter().collect()).unwrap())
}

fn subset(names: &[&str]) -> CoveringSet {
    CoveringSet::Subset(names.iter().map(|&name| name.into()).collect())
}

#[test]
fn reach_and_value_difference_choose_the_coverage() {
    let file = repeatable(
        &[
            passed("a", &[2, 3], &[3]),
            passed("b", &[2, 3], &[]),
            passed("c", &[], &[]),
        ],
        &outside(&[], &[]),
    );
    assert_eq!(
        coverage(3, &BTreeMap::new(), [(FIRST, file)]),
        [
            Coverage::NotReached,
            Coverage::NeverDiffers,
            needed([(FIRST, subset(&["a", "b"]))]),
        ]
    );
}

#[test]
fn the_covering_set_is_the_whole_file_when_no_subset_is_enough() {
    let file = repeatable(
        &[
            passed("a", &[1, 2, 3], &[1, 2]),
            passed("b", &[2], &[]),
            json!({ "id": "off", "outcome": "skipped" }),
        ],
        &outside(&[1, 3, 4], &[3, 4]),
    );
    let whole = needed([(FIRST, CoveringSet::Whole)]);
    assert_eq!(
        coverage(4, &BTreeMap::new(), [(FIRST, file)]),
        vec![whole; 4]
    );
}

#[test]
fn only_files_in_which_the_value_differs_are_needed() {
    let same = repeatable(
        &[passed("a", &[1], &[]), passed("b", &[], &[])],
        &outside(&[], &[]),
    );
    let differs = repeatable(
        &[passed("a", &[1], &[1]), passed("b", &[], &[])],
        &outside(&[], &[]),
    );
    assert_eq!(
        coverage(1, &BTreeMap::new(), [(FIRST, same), (SECOND, differs)]),
        [needed([(SECOND, subset(&["a"]))])]
    );
}

#[test]
fn a_file_with_two_different_runs_is_needed_for_each_imported_mutant() {
    let first = run_of(&[passed("a", &[1], &[1])], &outside(&[], &[]));
    let second = run_of(&[passed("a", &[], &[])], &outside(&[], &[]));
    let flaky = MeasuredFile::from_two_runs(first, &second).unwrap();
    let stable = repeatable(
        &[passed("a", &[4], &[]), passed("b", &[1], &[1])],
        &outside(&[], &[]),
    );
    let number = |number| NonZeroU32::new(number).unwrap();
    let imports = BTreeMap::from([(
        FIRST,
        vec![MutantRange {
            first: number(2),
            count: number(2),
        }],
    )]);
    let whole = || needed([(FIRST, CoveringSet::Whole)]);
    assert_eq!(
        coverage(4, &imports, [(FIRST, flaky), (SECOND, stable)]),
        [
            needed([(SECOND, subset(&["b"]))]),
            whole(),
            whole(),
            Coverage::NeverDiffers
        ]
    );
}

#[test]
fn two_runs_that_differ_only_in_cost_are_repeatable_and_keep_the_largest_costs() {
    let run = |test_ms: f64, load_ms: f64, timers: u64| {
        let mut test = passed("a", &[1], &[1]);
        test["wallMs"] = json!(test_ms);
        test["timers"] = json!(timers);
        let outcome = completed(&[test], &outside(&[], &[]));
        CompletedRun::from_reply(reply(&outcome, load_ms, load_ms + test_ms)).unwrap()
    };
    let measured = MeasuredFile::from_two_runs(run(30.0, 5.0, 2), &run(10.0, 7.0, 3)).unwrap();
    assert!(matches!(measured, MeasuredFile::Repeatable(_)));
    assert_eq!(measured.cost().wall, milliseconds(37.0));
    assert_eq!(measured.cost().timers, 3);
}

#[test]
fn runs_with_other_steps_tests_or_values_are_not_repeatable() {
    let nothing = outside(&[], &[]);
    let base = run_of(&[passed("a", &[1], &[1])], &nothing);
    let mut more_steps = passed("a", &[1], &[1]);
    more_steps["steps"] = json!(1);
    for other in [
        run_of(&[more_steps], &nothing),
        run_of(&[passed("a", &[1], &[])], &nothing),
        run_of(&[passed("b", &[1], &[1])], &nothing),
        run_of(&[passed("a", &[1], &[1])], &outside(&[1], &[])),
        run_of(
            &[
                passed("a", &[1], &[1]),
                json!({ "id": "b", "outcome": "skipped" }),
            ],
            &nothing,
        ),
    ] {
        let measured = MeasuredFile::from_two_runs(base.clone(), &other).unwrap();
        assert!(
            matches!(measured, MeasuredFile::Unrepeatable { .. }),
            "{other:?}"
        );
    }
}

#[test]
fn a_file_that_is_unsupported_or_fails_is_excluded_with_its_reason() {
    let mut file_error = completed(&[passed("a", &[], &[])], &outside(&[], &[]));
    file_error["fileErrors"] = json!(["bad hook"]);
    for (outcome, expected) in [
        (
            json!({ "kind": "unsupported", "reason": "vi.mock" }),
            ExclusionReason::Unsupported("vi.mock".into()),
        ),
        (
            completed(
                &[passed("b", &[], &[]), failed("a", "outside-body", &[])],
                &outside(&[], &[]),
            ),
            ExclusionReason::FailingOutsideBody {
                test: "a".into(),
                message: "no".into(),
            },
        ),
        (file_error, ExclusionReason::FailingFile("bad hook".into())),
    ] {
        let run = CompletedRun::from_reply(reply(&outcome, 0.0, 0.0));
        assert_eq!(run, Err(expected));
    }
}

#[test]
fn a_test_whose_body_fails_keeps_its_reach_and_is_known_to_fail() {
    let file = repeatable(
        &[
            failed("a", "body", &[1, 2]),
            passed("b", &[2], &[2]),
            passed("c", &[], &[]),
        ],
        &outside(&[], &[]),
    );
    assert_eq!(
        *file.known_failures(),
        BTreeMap::from([("a".into(), "no".into())])
    );
    assert_eq!(
        coverage(2, &BTreeMap::new(), [(FIRST, file)]),
        [
            needed([(FIRST, subset(&["a"]))]),
            needed([(FIRST, subset(&["a", "b"]))]),
        ]
    );
}

#[test]
fn a_test_that_fails_in_only_one_of_two_runs_excludes_its_file() {
    let run = |a: Value| run_of(&[a, failed("always", "body", &[])], &outside(&[], &[]));
    let red = || run(failed("a", "body", &[]));
    let green = || run(passed("a", &[], &[]));
    for (first, second) in [(red(), green()), (green(), red())] {
        assert_eq!(
            MeasuredFile::from_two_runs(first, &second),
            Err(ExclusionReason::UnrepeatableFailure {
                test: "a".into(),
                message: "no".into(),
            })
        );
    }
}

#[test]
fn two_runs_with_other_paths_and_the_same_failures_keep_the_known_failures() {
    let run = |reached: &[u32]| {
        let tests = [failed("a", "body", &[]), passed("b", reached, &[])];
        run_of(&tests, &outside(&[], &[]))
    };
    let measured = MeasuredFile::from_two_runs(run(&[1]), &run(&[])).unwrap();
    assert!(!measured.is_fully_repeatable());
    assert!(measured.known_failures().keys().eq([&"a".into()]));
}

#[test]
fn a_test_file_has_the_mutants_of_all_modules_below_it() {
    let module = |id: &str, dependencies: Value, mutants: Value| {
        json!({
            "id": id, "baseline": "", "mutant": "",
            "dependencies": dependencies, "mutants": mutants,
        })
    };
    let import = |id: &str| json!({ "specifier": id, "module": id });
    let manifest: Manifest = serde_json::from_value(json!({
        "root": "/",
        "modules": [
            module("/a.spec.ts", json!([import("/index.ts")]), Value::Null),
            module("/index.ts", json!([import("/a.ts")]), Value::Null),
            module(
                "/a.ts",
                json!([import("/index.ts"), { "specifier": "fs", "builtin": "node:fs" }]),
                json!({ "first": 1, "count": 2 }),
            ),
            module("/b.ts", json!([]), json!({ "first": 3, "count": 1 })),
            module("/c.spec.ts", json!([]), Value::Null),
        ],
        "testFiles": [{ "id": 0, "module": "/a.spec.ts" }, { "id": 1, "module": "/c.spec.ts" }],
        "mutants": [],
    }))
    .unwrap();
    let first_module = manifest.modules[2].mutants.unwrap();
    assert_eq!(
        mutants_in_imports(&manifest),
        BTreeMap::from([(FIRST, vec![first_module])])
    );
}

#[test]
fn each_test_file_has_the_mutants_of_all_modules_below_the_setup_files() {
    let module = |id: &str, imports: &[&str], mutants: Value| {
        let dependencies: Vec<_> = imports
            .iter()
            .map(|id| json!({ "specifier": id, "module": id }))
            .collect();
        json!({
            "id": id, "baseline": "", "mutant": "",
            "dependencies": dependencies, "mutants": mutants,
        })
    };
    let manifest: Manifest = serde_json::from_value(json!({
        "root": "/",
        "modules": [
            module("/a.spec.ts", &["/a.ts"], Value::Null),
            module("/a.ts", &[], json!({ "first": 1, "count": 1 })),
            module("/alone.spec.ts", &[], Value::Null),
            module("/setup.ts", &["/state.ts"], json!({ "first": 2, "count": 1 })),
            module("/state.ts", &["/a.ts"], json!({ "first": 3, "count": 1 })),
            module("/unused.ts", &[], json!({ "first": 4, "count": 1 })),
        ],
        "testFiles": [{ "id": 0, "module": "/a.spec.ts" }, { "id": 1, "module": "/alone.spec.ts" }],
        "setupFiles": ["/setup.ts"],
        "mutants": [],
    }))
    .unwrap();
    let first_mutants: Vec<_> = mutants_in_imports(&manifest)
        .into_iter()
        .map(|(file, ranges)| {
            let mut first: Vec<_> = ranges.iter().map(|range| range.first.get()).collect();
            first.sort_unstable();
            (file.0, first)
        })
        .collect();
    assert_eq!(first_mutants, [(0, vec![1, 2, 3]), (1, vec![1, 2, 3])]);
}

#[test]
fn work_that_is_time_sensitive_in_one_of_two_runs_makes_its_failures_suspect() {
    let run = |sensitive: &[&str], steps: u64| {
        let marked = |name: &str, mut reach: Value| {
            reach["isTimeSensitive"] = json!(sensitive.contains(&name));
            reach
        };
        let mut tests = ["a", "b", "c"].map(|name| marked(name, passed(name, &[], &[])));
        tests[0]["steps"] = json!(steps);
        run_of(&tests, &marked("outside", outside(&[], &[])))
    };
    let steady = |names: &[&str]| TimeSensitivity::EverywhereExcept {
        steady_tests: names.iter().map(|&name| name.into()).collect(),
    };
    for (first, second, expected) in [
        (&[][..], &[][..], TimeSensitivity::Nowhere),
        (&["a"], &[], steady(&["b", "c"])),
        (&[], &["a"], steady(&["b", "c"])),
        (&["a"], &["b"], steady(&["c"])),
        (&["outside"], &[], steady(&["a", "b", "c"])),
    ] {
        for steps_of_second in [0, 1] {
            let second = run(second, steps_of_second);
            let file = MeasuredFile::from_two_runs(run(first, 0), &second).unwrap();
            assert_eq!(file.is_fully_repeatable(), steps_of_second == 0);
            assert_eq!(file.time_sensitivity(), expected);
        }
    }
}

#[test]
fn deferred_mutants_without_observation_never_differ_and_test_observations_stay_scoped() {
    let mut outside_deferred = outside(&[], &[]);
    outside_deferred["deferred"] = json!([1, 2]);
    let file = repeatable(
        &[passed("a", &[2], &[2]), passed("b", &[], &[])],
        &outside_deferred,
    );
    assert_eq!(
        coverage(2, &BTreeMap::new(), [(FIRST, file)]),
        [Coverage::NeverDiffers, needed([(FIRST, subset(&["a"]))])]
    );
}

#[test]
fn load_observed_and_reaching_only_helpers_transform_coverage() {
    let file = repeatable(
        &[passed("a", &[1], &[1]), passed("b", &[], &[])],
        &outside(&[2], &[2]),
    );
    let measured = BTreeMap::from([(FIRST, file)]);
    let observed = load_observed_mutants(&measured);
    assert!(observed.contains_key(&mutant(2)));
    assert!(!observed.contains_key(&mutant(1)));

    let mut cov = coverage_by_mutant((1..=2).map(mutant), &BTreeMap::new(), &measured);
    apply_reaching_only(&mut cov);
    assert_eq!(
        cov[&mutant(1)],
        needed([(FIRST, CoveringSet::ReachingOnly(vec!["a".into()]))])
    );
    assert_eq!(cov[&mutant(2)], needed([(FIRST, CoveringSet::Whole)]));
}

fn imports_of_first(count: u32) -> MutantsInImports {
    BTreeMap::from([(
        FIRST,
        vec![MutantRange {
            first: NonZeroU32::MIN,
            count: NonZeroU32::new(count).unwrap(),
        }],
    )])
}

fn random_test_among_two_steady_tests() -> MeasuredFile {
    let run = |random: &[u32]| {
        run_of(
            &[
                passed("a", &[1, 5], &[1]),
                passed("m-random", random, random),
                passed("z", &[2], &[2]),
            ],
            &outside(&[4], &[4]),
        )
    };
    MeasuredFile::from_two_runs(run(&[1]), &run(&[2, 3])).unwrap()
}

#[test]
fn an_unrepeatable_test_joins_the_covering_set_of_each_imported_mutant() {
    let file = random_test_among_two_steady_tests();
    assert_eq!(
        coverage(7, &imports_of_first(6), [(FIRST, file)]),
        [
            needed([(FIRST, subset(&["a", "m-random"]))]),
            needed([(FIRST, subset(&["m-random", "z"]))]),
            needed([(FIRST, subset(&["m-random"]))]),
            needed([(FIRST, CoveringSet::Whole)]),
            needed([(FIRST, subset(&["a", "m-random"]))]),
            needed([(FIRST, subset(&["m-random"]))]),
            Coverage::NotReached,
        ]
    );
}

#[test]
fn a_mutant_that_all_tests_of_a_partly_repeatable_file_can_reach_needs_the_whole_file() {
    let run = |random: &[u32]| {
        let tests = [passed("a", &[1], &[1]), passed("random", random, random)];
        run_of(&tests, &outside(&[], &[]))
    };
    let file = MeasuredFile::from_two_runs(run(&[]), &run(&[2])).unwrap();
    assert_eq!(
        coverage(2, &imports_of_first(2), [(FIRST, file)]),
        [
            needed([(FIRST, CoveringSet::Whole)]),
            needed([(FIRST, subset(&["random"]))]),
        ]
    );
}

#[test]
fn a_partly_repeatable_file_counts_the_mutants_that_either_run_reached() {
    assert_eq!(random_test_among_two_steady_tests().reached_mutants(), 5);
}

#[test]
fn runs_with_another_structure_are_unrepeatable_although_a_test_repeats() {
    let nothing = outside(&[], &[]);
    let [a, b] = ["a", "b"].map(|name| passed(name, &[1], &[1]));
    let tests = [a.clone(), b.clone()];
    let mut in_one_group = completed(&tests, &nothing);
    in_one_group["concurrentGroups"] = json!([["a", "b"]]);
    let skipped = json!({ "id": "c", "outcome": "skipped" });
    let base = run_of(&tests, &nothing);
    for other in [
        run_of(&tests, &outside(&[2], &[])),
        run_of(&[a.clone(), passed("c", &[1], &[1])], &nothing),
        run_of(&tests[..1], &nothing),
        run_of(&[a, b, skipped], &nothing),
        CompletedRun::from_reply(reply(&in_one_group, 0.0, 0.0)).unwrap(),
    ] {
        for (first, second) in [(&base, &other), (&other, &base)] {
            let measured = MeasuredFile::from_two_runs(first.clone(), second).unwrap();
            assert!(
                matches!(measured, MeasuredFile::Unrepeatable { .. }),
                "{other:?}"
            );
        }
    }
}

#[test]
fn a_file_in_which_no_test_repeats_is_unrepeatable() {
    let run = |reached: &[u32]| {
        let tests = ["a", "b"].map(|name| passed(name, reached, reached));
        run_of(&tests, &outside(&[], &[]))
    };
    let measured = MeasuredFile::from_two_runs(run(&[1]), &run(&[])).unwrap();
    assert!(matches!(measured, MeasuredFile::Unrepeatable { .. }));
    assert!(!measured.is_fully_repeatable());
}

#[test]
fn a_file_without_tests_that_repeats_is_fully_repeatable() {
    assert!(repeatable(&[], &outside(&[1], &[1])).is_fully_repeatable());
}

#[test]
fn only_a_fully_repeatable_file_is_batched() {
    let steady = repeatable(
        &[passed("a", &[1], &[1]), passed("b", &[], &[])],
        &outside(&[], &[]),
    );
    let random = random_test_among_two_steady_tests();
    assert!(steady.is_fully_repeatable() && steady.can_batch_mutant(mutant(1)));
    assert!(!random.is_fully_repeatable() && !random.can_batch_mutant(mutant(1)));
}

#[test]
fn a_widened_reach_holds_the_mutants_of_both_runs_and_the_largest_counts() {
    let reach = |reached: &[u32], differing: &[u32], deferred: &[u32], steps: u64| -> Reach {
        let mut reach = outside(reached, differing);
        reach["deferred"] = json!(deferred);
        reach["steps"] = json!(steps);
        serde_json::from_value(reach).unwrap()
    };
    let first = reach(&[2, 5], &[5], &[7], 9);
    let second = reach(&[1, 2], &[1, 5], &[3, 7], 4);
    let expected = reach(&[1, 2, 5], &[1, 5], &[3, 7], 9);
    for (mut widened, other) in [(first.clone(), &second), (second.clone(), &first)] {
        widened.widen_to(other);
        assert_eq!(widened, expected);
    }
}

#[test]
fn costly_subsets_collapse_to_whole_while_cheap_and_reaching_only_stay() {
    use crate::baseline::coverage::collapse_costly_subsets;
    let test_entry = |name: &str, wall_ms: f64, steps: u64| {
        json!({
            "id": name,
            "outcome": "passed",
            "wallMs": wall_ms,
            "reached": [1],
            "differing": [1],
            "steps": steps,
            "evaluations": 1,
            "timers": 0,
            "isTimeSensitive": false,
        })
    };
    let file_with = |file: TestFileId, tests: &[serde_json::Value]| {
        (file, repeatable(tests, &outside(&[], &[])))
    };
    let measured = BTreeMap::from([
        file_with(
            TestFileId(0),
            &[test_entry("a", 15.0, 600), test_entry("b", 10.0, 500)],
        ),
        file_with(
            TestFileId(1),
            &[test_entry("a", 1.0, 800), test_entry("b", 1.0, 400)],
        ),
        file_with(
            TestFileId(2),
            &[test_entry("a", 5.0, 200), test_entry("b", 30.0, 1_000)],
        ),
        file_with(
            TestFileId(3),
            &[test_entry("a", 10.0, 500), test_entry("b", 5.0, 200)],
        ),
    ]);
    let mut coverage = BTreeMap::from([
        (
            mutant(1),
            Coverage::Needed(
                NeededFiles::new(BTreeMap::from([
                    (TestFileId(0), CoveringSet::Subset(vec!["a".into()])),
                    (TestFileId(1), CoveringSet::Subset(vec!["a".into()])),
                    (TestFileId(2), CoveringSet::Subset(vec!["a".into()])),
                    (TestFileId(3), CoveringSet::Subset(vec!["a".into()])),
                ]))
                .unwrap(),
            ),
        ),
        (
            mutant(2),
            Coverage::Needed(
                NeededFiles::new(BTreeMap::from([(
                    TestFileId(0),
                    CoveringSet::ReachingOnly(vec!["a".into()]),
                )]))
                .unwrap(),
            ),
        ),
    ]);
    collapse_costly_subsets(&mut coverage, &measured);
    let covering = |id: u32, file: u32| match &coverage[&mutant(id)] {
        Coverage::Needed(needed) => needed
            .iter()
            .find(|(f, _)| *f == TestFileId(file))
            .unwrap()
            .1
            .clone(),
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(covering(1, 0), CoveringSet::Whole);
    assert_eq!(covering(1, 1), CoveringSet::Whole);
    assert_eq!(covering(1, 2), CoveringSet::Subset(vec!["a".into()]));
    assert_eq!(covering(1, 3), CoveringSet::Subset(vec!["a".into()]));
    assert_eq!(covering(2, 0), CoveringSet::ReachingOnly(vec!["a".into()]));
}

#[test]
fn first_test_reaching_uses_execution_order_and_respects_outside_and_concurrency() {
    let first_run = run_of(
        &[
            passed("z-first", &[1], &[1]),
            passed("a-second", &[1, 2], &[1, 2]),
        ],
        &outside(&[3], &[3]),
    );
    assert_eq!(
        first_run.test_order,
        vec![TestName::from("z-first"), TestName::from("a-second")]
    );
    assert_eq!(
        first_run.first_test_reaching(mutant(1)),
        Some(&TestName::from("z-first"))
    );
    assert_eq!(
        first_run.first_test_reaching(mutant(2)),
        Some(&TestName::from("a-second"))
    );
    assert_eq!(first_run.first_test_reaching(mutant(3)), None);

    let reordered = run_of(
        &[
            passed("a-second", &[1, 2], &[1, 2]),
            passed("z-first", &[1], &[1]),
        ],
        &outside(&[3], &[3]),
    );
    assert!(!first_run.has_same_structure_as(&reordered));

    let concurrent = CompletedRun::from_reply(reply(
        &json!({
            "kind": "completed",
            "tests": [passed("z-first", &[1], &[1]), passed("a-second", &[2], &[2])],
            "outsideTests": outside(&[], &[]),
            "concurrentGroups": [["z-first", "a-second"]],
            "fileErrors": [],
        }),
        1.0,
        1.0,
    ))
    .unwrap();
    assert_eq!(concurrent.first_test_reaching(mutant(1)), None);

    let unrepeatable_first = run_of(
        &[passed("z-first", &[], &[]), passed("a-second", &[2], &[2])],
        &outside(&[], &[]),
    );
    let unrepeatable_second = run_of(
        &[passed("z-first", &[9], &[9]), passed("a-second", &[2], &[2])],
        &outside(&[], &[]),
    );
    let measured = MeasuredFile::from_two_runs(unrepeatable_first, &unrepeatable_second).unwrap();
    assert_eq!(
        measured.visit_start_before(mutant(2)),
        Some(&TestName::from("z-first"))
    );
}
