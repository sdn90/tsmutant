use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::ops::ControlFlow;
use std::time::Duration;

use serde_json::{Value, json};

use crate::baseline::cost::{ProcessorUse, RunCounts};
use crate::baseline::file::MeasuredFile;
use crate::baseline::relevance::RelevanceOfStockFiles;
use crate::baseline::routes::{StockFiles, StockReason};
use crate::baseline::run::CompletedRun;
use crate::baseline::tests::{failed as failed_test, passed as passed_test, reply, run_of};
use crate::modules::manifest::Manifest;
use crate::mutants::id::MutantId;
use crate::schedule::budget::RunBudget;
use crate::schedule::mutants::{START_OF_STOCK_LANE, work_items};
use crate::schedule::plan::{RunPurpose, plan_runs};
use crate::schedule::work::{
    ClosedMutant, Detection, MutantWork, OpenMutant, RunEnd, SuspectFailures, Usability,
};
use crate::suite::file::{TestFileId, TestName};
use crate::verdict::Selection::{Covering, Whole};
use crate::verdict::{Coverage, CoveringSelection, CoveringSet, NeededFiles, Status, status};
use crate::workers::process::WorkerExit;
use crate::workers::protocol::{CountsByTest, EvidenceOutcome, RunLimit};
use crate::workers::run_loop::RunLoop;

const MUTANT: MutantId = MutantId(NonZeroU32::MIN);

fn measured(tests: &[(&str, u64, u64)], load_ms: u32) -> MeasuredFile {
    let tests: Vec<_> = tests
        .iter()
        .map(|&(id, wall, steps)| (id, wall, steps, 0))
        .collect();
    measured_with_timers(&tests, load_ms)
}

fn measured_with_timers(tests: &[(&str, u64, u64, u64)], load_ms: u32) -> MeasuredFile {
    measured_with_reach(&[], tests, load_ms)
}

fn measured_with_reach(
    reached: &[u32],
    tests: &[(&str, u64, u64, u64)],
    load_ms: u32,
) -> MeasuredFile {
    let results: Vec<Value> = tests
        .iter()
        .map(|(id, wall_ms, steps, timers)| {
            json!({
                "id": id, "outcome": "passed", "wallMs": wall_ms,
                "reached": reached, "differing": [], "steps": steps, "evaluations": 0, "timers": timers, "isTimeSensitive": false,
            })
        })
        .collect();
    let outcome = json!({
        "kind": "completed", "tests": results, "concurrentGroups": [], "fileErrors": [],
        "outsideTests": { "reached": [], "differing": [], "steps": 3, "evaluations": 4, "timers": 0, "isTimeSensitive": false },
    });
    let load = f64::from(load_ms);
    let run = CompletedRun::from_reply(reply(&outcome, load, load)).unwrap();
    MeasuredFile::from_two_runs(run.clone(), &run).unwrap()
}

fn subset(name: &str) -> CoveringSet {
    CoveringSet::Subset(vec![name.into()])
}

fn needed(files: impl IntoIterator<Item = (u32, CoveringSet)>) -> NeededFiles {
    let files = files.into_iter().map(|(file, set)| (TestFileId(file), set));
    NeededFiles::new(files.collect()).unwrap()
}

#[test]
fn covering_runs_go_first_and_each_group_is_sorted_by_timers_then_reach_then_steps() {
    let files = [
        measured_with_reach(&[1], &[("covering", 1, 0, 1), ("other", 1, 0, 0)], 0),
        measured_with_reach(&[1], &[("covering", 9, 30, 0), ("other", 1, 0, 9)], 0),
        measured_with_reach(&[1, 2], &[("only", 1, 0, 0)], 0),
        measured_with_reach(&[1], &[("covering", 500, 20, 0), ("other", 1, 5, 0)], 0),
    ];
    let files: BTreeMap<_, _> = (0..).map(TestFileId).zip(files).collect();
    let needed = needed([
        (0, subset("covering")),
        (1, subset("covering")),
        (2, CoveringSet::Whole),
        (3, subset("covering")),
    ]);
    let order: Vec<_> = plan_runs(
        MUTANT,
        &needed,
        &files,
        &StockFiles::default(),
        &RelevanceOfStockFiles::default(),
    )
    .iter()
    .map(|run| (run.file.0, run.tests.selection()))
    .collect();
    assert_eq!(
        order,
        [
            (3, Covering),
            (1, Covering),
            (2, Whole),
            (0, Covering),
            (3, Whole),
            (0, Whole),
            (1, Whole),
        ]
    );
}

#[test]
fn a_run_has_the_run_loop_of_its_file_and_the_fast_files_go_first() {
    let files: BTreeMap<_, _> = (0..3)
        .map(|file| (TestFileId(file), measured(&[("a", 1, 0), ("b", 1, 0)], 0)))
        .collect();
    let stock = [0, 2].map(|file| (TestFileId(file), StockReason::Chosen));
    let needed = needed((0..3).map(|file| (file, subset("a"))));
    let runs: Vec<_> = plan_runs(
        MUTANT,
        &needed,
        &files,
        &StockFiles::from_iter(stock),
        &RelevanceOfStockFiles::default(),
    )
    .iter()
    .map(|run| (run.file.0, run.run_loop))
    .collect();
    let covering = [(1, RunLoop::Fast), (0, RunLoop::Stock), (2, RunLoop::Stock)];
    assert_eq!(runs, [covering, covering].concat());
}

fn order_of_stock_files<const FILES: usize>(files: [(&str, MeasuredFile); FILES]) -> Vec<u32> {
    let source = |path, first, count| json!({ "id": path, "baseline": "", "mutant": "", "dependencies": [], "mutants": { "first": first, "count": count } });
    let paths = files.each_ref().map(|(path, _)| *path);
    let test_files: Vec<_> = (0..)
        .zip(paths)
        .map(|(id, module): (u32, _)| json!({ "id": id, "module": module }))
        .collect();
    let manifest: Manifest = serde_json::from_value(json!({
        "root": "/p", "mutants": [], "testFiles": test_files,
        "modules": [source("/p/src/userSettings.ts", 1, 3), source("/p/src/menu.ts", 4, 5)],
    }))
    .unwrap();
    let measured: BTreeMap<_, _> = (0..)
        .map(TestFileId)
        .zip(files.map(|(_, measured)| measured))
        .collect();
    let stock = measured.keys().map(|&file| (file, StockReason::Chosen));
    let stock = StockFiles::from_iter(stock);
    let relevance = RelevanceOfStockFiles::new(&manifest, &measured, &stock);
    let needed = needed(measured.keys().map(|file| (file.0, CoveringSet::Whole)));
    plan_runs(MUTANT, &needed, &measured, &stock, &relevance)
        .iter()
        .map(|run| run.file.0)
        .collect()
}

fn reaches(mutants: &[u32]) -> MeasuredFile {
    measured_with_reach(mutants, &[("a", 1, 0, 0)], 0)
}

#[test]
fn the_stock_file_with_the_name_most_like_the_source_goes_first() {
    let order = order_of_stock_files([
        ("/p/tests/menu.test.ts", reaches(&[1])),
        ("/p/tests/settings-and-menu.test.ts", reaches(&[1])),
        ("/p/tests/user-settings.test.tsx", reaches(&[1, 4, 5, 6])),
        ("/p/tests/settings.test.ts", reaches(&[1])),
    ]);
    assert_eq!(order, [2, 3, 1, 0]);
}

#[test]
fn stock_files_with_equal_names_run_by_the_part_of_their_reach_that_is_in_the_source() {
    let narrow_but_elsewhere = reaches(&[1, 4]);
    let slow_unit_test = measured_with_reach(&[1, 2, 3, 4], &[("a", 9, 9, 9)], 0);
    let order = order_of_stock_files([
        ("/p/tests/a.test.ts", narrow_but_elsewhere),
        ("/p/tests/b.test.ts", slow_unit_test),
    ]);
    assert_eq!(order, [1, 0]);
}

#[test]
fn a_stock_file_with_two_different_baseline_runs_goes_after_a_file_that_reaches_the_mutant() {
    let outside = json!({ "reached": [], "differing": [], "steps": 0, "evaluations": 0, "timers": 0, "isTimeSensitive": false });
    let [first, second] =
        [&[1][..], &[]].map(|reached| run_of(&[passed_test("a", reached, reached)], &outside));
    let unrepeatable = MeasuredFile::from_two_runs(first, &second).unwrap();
    let with_timer = measured_with_reach(&[1, 4, 5, 6], &[("a", 1, 0, 1)], 0);
    let order = order_of_stock_files([
        ("/p/tests/a.test.ts", unrepeatable),
        ("/p/tests/b.test.ts", with_timer),
    ]);
    assert_eq!(order, [1, 0]);
}

#[test]
fn the_timer_budget_has_a_share_for_each_selected_test_that_starts_timers() {
    let files = BTreeMap::from([(
        TestFileId(0),
        measured_with_timers(&[("a", 1, 0, 2), ("b", 1, 0, 4), ("c", 1, 0, 0)], 0),
    )]);
    let covering = CoveringSet::Subset(vec!["a".into(), "c".into()]);
    let runs = plan_runs(
        MUTANT,
        &needed([(0, covering)]),
        &files,
        &StockFiles::default(),
        &RelevanceOfStockFiles::default(),
    );
    let shares: Vec<Vec<_>> = runs
        .iter()
        .map(|run| run.budget.timers.tests.iter().collect())
        .collect();
    let [a, b] = ["a", "b"].map(TestName::from);
    assert_eq!(shares, [vec![(&a, &10)], vec![(&a, &10), (&b, &20)]]);
    assert!(runs[0].budget.timers.outside_tests > 0);
}

#[test]
fn the_budget_of_a_run_counts_the_selected_tests_and_the_code_outside_tests() {
    let files = BTreeMap::from([(
        TestFileId(0),
        measured(&[("a", 100, 50), ("b", 900, 5000)], 10),
    )]);
    let runs = plan_runs(
        MUTANT,
        &needed([(0, subset("a"))]),
        &files,
        &StockFiles::default(),
        &RelevanceOfStockFiles::default(),
    );
    let budgets: Vec<_> = runs.iter().map(|run| run.budget.clone()).collect();
    let budget = |steps: &[(&str, u64)], wall_ms| {
        let counts = RunCounts {
            steps: CountsByTest {
                outside_tests: 3,
                tests: steps
                    .iter()
                    .map(|&(id, count)| (id.into(), count))
                    .collect(),
            },
            timers: CountsByTest::default(),
        };
        RunBudget::for_baseline(Duration::from_millis(wall_ms), counts)
    };
    assert_eq!(
        budgets,
        [
            budget(&[("a", 50)], 110),
            budget(&[("a", 50), ("b", 5000)], 1010)
        ]
    );
    assert!(budgets[0].steps.outside_tests > 3 && budgets[0].steps.tests[&"a".into()] > 50);
    assert!(budgets[0].wall_clock > Duration::from_millis(110));
}

#[test]
fn a_run_names_its_known_failing_tests_and_counts_them_in_its_budget() {
    let mut red = failed_test("red", "body", &[]);
    red["steps"] = json!(40);
    red["timers"] = json!(2);
    let tests = [
        red,
        failed_test("other red", "body", &[]),
        passed_test("green", &[], &[]),
    ];
    let outside = json!({ "reached": [], "differing": [], "steps": 0, "evaluations": 0, "timers": 0, "isTimeSensitive": false });
    let run = run_of(&tests, &outside);
    let file = MeasuredFile::from_two_runs(run.clone(), &run).unwrap();
    let files = BTreeMap::from([(TestFileId(0), file)]);
    let covering = CoveringSet::Subset(vec!["green".into(), "red".into()]);
    let runs = plan_runs(
        MUTANT,
        &needed([(0, covering)]),
        &files,
        &StockFiles::default(),
        &RelevanceOfStockFiles::default(),
    );
    let names =
        |names: &[&str]| -> Vec<TestName> { names.iter().map(|&name| name.into()).collect() };
    assert_eq!(runs[0].known_failing, names(&["red"]));
    assert_eq!(runs[1].known_failing, names(&["other red", "red"]));
    for run in &runs {
        assert_eq!(run.budget.steps.tests[&"red".into()], 400);
        assert_eq!(run.budget.timers.tests[&"red".into()], 10);
    }
}

fn file_with_use(cpu: Duration, idle: Duration) -> MeasuredFile {
    let outside = json!({ "reached": [], "differing": [], "steps": 0, "evaluations": 0, "timers": 0, "isTimeSensitive": false });
    let mut run = run_of(&[passed_test("green", &[], &[])], &outside);
    run.processor_use = ProcessorUse { cpu, idle };
    MeasuredFile::from_two_runs(run.clone(), &run).unwrap()
}

#[test]
fn stock_mutants_use_sleeping_lanes_only_if_they_sleep_longer_than_the_lanes_start() {
    let sleeping_mutants = |stock: &StockFiles, idle: Duration| {
        let files = BTreeMap::from([(TestFileId(0), file_with_use(Duration::ZERO, idle))]);
        let whole = needed([(0, CoveringSet::Whole)]);
        let runs = plan_runs(
            MUTANT,
            &whole,
            &files,
            stock,
            &RelevanceOfStockFiles::default(),
        );
        let open = OpenMutant::new(MUTANT, runs).unwrap();
        let items = work_items(vec![open], &files, 4);
        assert_eq!(items.busy.len() + items.sleeping.len(), 1);
        items.sleeping.len()
    };
    let in_stock = StockFiles::from_iter([(TestFileId(0), StockReason::Chosen)]);
    let start_of_all_lanes = START_OF_STOCK_LANE * 4;
    let one = Duration::from_millis(1);
    assert_eq!(sleeping_mutants(&in_stock, start_of_all_lanes - one), 0);
    assert_eq!(sleeping_mutants(&in_stock, start_of_all_lanes), 1);
    assert_eq!(sleeping_mutants(&StockFiles::default(), one), 1);
}

#[test]
fn stock_mutants_that_sleep_on_a_busy_lane_run_first_and_the_longest_sleep_leads() {
    let ms = Duration::from_millis;
    let files = BTreeMap::from([
        (TestFileId(0), file_with_use(ms(9), ms(0))),
        (TestFileId(1), file_with_use(ms(0), ms(10))),
        (TestFileId(2), file_with_use(ms(0), ms(30))),
    ]);
    let stock = files.keys().map(|&file| (file, StockReason::Chosen));
    let stock = StockFiles::from_iter(stock);
    let open = (0..3)
        .map(|file| {
            let whole = needed([(file, CoveringSet::Whole)]);
            let runs = plan_runs(
                MUTANT,
                &whole,
                &files,
                &stock,
                &RelevanceOfStockFiles::default(),
            );
            OpenMutant::new(MUTANT, runs).unwrap()
        })
        .collect();
    let items = work_items(open, &files, 4);
    let order: Vec<_> = items
        .busy
        .iter()
        .flat_map(|open| open.runs().map(|run| run.file))
        .collect();
    assert_eq!(order, [TestFileId(2), TestFileId(1), TestFileId(0)]);
}

fn open_with_two_runs() -> (OpenMutant, Coverage) {
    open_with_file(measured(&[("a", 1, 0), ("b", 1, 0)], 0))
}

fn open_with_time_sensitive_test(name: &str) -> OpenMutant {
    let tests = ["a", "b"].map(|test| {
        let mut result = passed_test(test, &[], &[]);
        result["isTimeSensitive"] = json!(test == name);
        result
    });
    let outside = json!({ "reached": [], "differing": [], "steps": 0, "evaluations": 0, "timers": 0, "isTimeSensitive": false });
    let run = run_of(&tests, &outside);
    open_with_file(MeasuredFile::from_two_runs(run.clone(), &run).unwrap()).0
}

fn open_with_file(file: MeasuredFile) -> (OpenMutant, Coverage) {
    let files = BTreeMap::from([(TestFileId(0), file)]);
    let needed = needed([(0, subset("a"))]);
    let runs = plan_runs(
        MUTANT,
        &needed,
        &files,
        &StockFiles::default(),
        &RelevanceOfStockFiles::default(),
    );
    (
        OpenMutant::new(MUTANT, runs).unwrap(),
        Coverage::Needed(needed),
    )
}

fn passed() -> RunEnd {
    RunEnd::Outcome(EvidenceOutcome::Passed)
}

fn failed() -> RunEnd {
    RunEnd::Outcome(EvidenceOutcome::Failed {
        test: None,
        message: String::new(),
    })
}

fn failed_in(test: &str) -> RunEnd {
    RunEnd::Outcome(EvidenceOutcome::Failed {
        test: Some(test.into()),
        message: String::new(),
    })
}

fn over(limit: RunLimit) -> RunEnd {
    RunEnd::Outcome(EvidenceOutcome::OverBudget { limit })
}

fn stopped(exit: &WorkerExit) -> RunEnd {
    RunEnd::WorkerStopped(exit.clone())
}

fn refused() -> WorkerExit {
    WorkerExit::Refused {
        errors: "broken".into(),
    }
}

fn covering_a() -> CoveringSelection {
    CoveringSelection {
        file: TestFileId(0),
        tests: vec!["a".into()],
    }
}

fn close(ends: Vec<RunEnd>) -> (ClosedMutant, Status) {
    close_with(Usability::Usable, ends)
}

fn close_with(covering: Usability, ends: Vec<RunEnd>) -> (ClosedMutant, Status) {
    let (mut open, coverage) = open_with_two_runs();
    let selection = covering_a();
    let coverage = match covering {
        Usability::Usable => coverage,
        Usability::Unusable => coverage.without(&[&selection]),
    };
    let count = ends.len();
    for (index, end) in ends.into_iter().enumerate() {
        let work = match open.after(end) {
            MutantWork::Suspected(suspect) => {
                assert_eq!(*suspect.covering(), selection);
                suspect.judge(covering)
            }
            MutantWork::Open(next) | MutantWork::Interrupted(next) => ControlFlow::Continue(next),
            MutantWork::Closed(closed) => ControlFlow::Break(closed),
        };
        match work {
            ControlFlow::Continue(next) => open = next,
            ControlFlow::Break(closed) => {
                assert_eq!(index + 1, count, "the mutant closed too early");
                let status = status(&closed.evidence, MUTANT, &coverage, None, false);
                return (closed, status);
            }
        }
    }
    panic!("the mutant is still open")
}

#[test]
fn a_mutant_closes_at_the_first_detection_or_after_all_runs() {
    let survived = close(vec![passed(), passed()]).1;
    assert_eq!(survived, Status::Survived);
    for ends in [vec![failed()], vec![passed(), failed()]] {
        assert!(matches!(close(ends).1, Status::Killed { .. }));
    }
    for limit in [RunLimit::Steps, RunLimit::Timers, RunLimit::NoProgress] {
        assert!(matches!(close(vec![over(limit)]).1, Status::Timeout { .. }));
    }
}

#[test]
fn a_run_that_loses_its_worker_goes_back_and_starts_again() {
    let (open, _) = open_with_two_runs();
    let lost = open.next_run().clone();
    let MutantWork::Interrupted(open) = open.after(stopped(&WorkerExit::Crashed)) else {
        panic!("the work item goes back to the queue")
    };
    assert_eq!(*open.next_run(), lost);

    let survived = close(vec![
        stopped(&WorkerExit::Crashed),
        passed(),
        stopped(&refused()),
        passed(),
    ]);
    assert_eq!(survived.1, Status::Survived);
}

#[test]
fn a_mutant_that_crashes_two_workers_is_killed_but_a_harness_error_is_no_verdict() {
    let crash = || stopped(&WorkerExit::Crashed);
    assert!(matches!(
        close(vec![crash(), crash()]).1,
        Status::Killed { .. }
    ));

    let error = || stopped(&refused());
    let (closed, status) = close(vec![error(), error(), passed()]);
    assert_eq!(status, Status::Pending);
    assert_eq!(closed.detection, None);
    assert!(closed.undecided[0].contains("broken"));
}

#[test]
fn an_unsupported_run_gives_no_verdict_but_a_later_run_can_still_kill() {
    let unsupported = || {
        RunEnd::Outcome(EvidenceOutcome::Unsupported {
            reason: "vi.mock".into(),
        })
    };
    assert_eq!(close(vec![unsupported(), passed()]).1, Status::Pending);
    let (closed, status) = close(vec![unsupported(), failed()]);
    assert!(matches!(status, Status::Killed { .. }));
    assert!(matches!(closed.detection, Some(Detection::Failure { .. })));
}

#[test]
fn each_detection_by_an_unusable_selection_leaves_the_verdict_to_the_whole_file() {
    let crash = || stopped(&WorkerExit::Crashed);
    for detection in [
        vec![failed()],
        vec![over(RunLimit::Steps)],
        vec![RunEnd::NoAnswer, RunEnd::NoAnswer],
        vec![crash(), crash()],
    ] {
        let then = |whole: RunEnd| {
            let ends = detection.iter().cloned().chain([whole]).collect();
            close_with(Usability::Unusable, ends)
        };
        let (closed, status) = then(passed());
        assert_eq!((closed.detection, status), (None, Status::Survived));

        let Status::Killed { witness } = then(failed()).1 else {
            panic!("the whole file kills the mutant")
        };
        assert_eq!(witness.selection, Whole);
    }
}

#[test]
fn only_a_selection_that_passes_with_no_mutant_is_usable() {
    let unsupported = RunEnd::Outcome(EvidenceOutcome::Unsupported {
        reason: "vi.mock".into(),
    });
    let missing = RunEnd::Outcome(EvidenceOutcome::MissingTests {
        tests: vec!["a".into()],
    });
    for end in [
        failed(),
        over(RunLimit::WallClock),
        unsupported,
        missing,
        RunEnd::NoAnswer,
        stopped(&WorkerExit::Crashed),
    ] {
        assert_eq!(
            Usability::from_run_with_no_mutant(&end),
            Usability::Unusable
        );
    }
    assert_eq!(
        Usability::from_run_with_no_mutant(&passed()),
        Usability::Usable
    );
}

fn confirmation(work: MutantWork) -> OpenMutant {
    match work {
        MutantWork::Open(open) if open.purpose() == RunPurpose::Confirmation => open,
        work => panic!("the same run starts one more time: {work:?}"),
    }
}

#[test]
fn a_suspect_failure_that_does_not_repeat_counts_as_a_pass() {
    let open = open_with_time_sensitive_test("a");
    let covering = open.next_run().clone();
    let open = confirmation(open.after(failed_in("a")));
    assert_eq!(*open.next_run(), covering);
    let MutantWork::Open(open) = open.after(passed()) else {
        panic!("the whole file is next")
    };
    assert_eq!(open.next_run().tests.selection(), Whole);
    assert_eq!(open.purpose(), RunPurpose::Evidence);

    let open = confirmation(open.after(failed_in("a")));
    let MutantWork::Closed(closed) = open.after(passed()) else {
        panic!("all runs are done")
    };
    let expected = SuspectFailures {
        seen: 2,
        not_repeated: 2,
    };
    assert_eq!(
        (closed.detection, closed.suspect_failures),
        (None, expected)
    );
    let coverage = Coverage::Needed(needed([(0, subset("a"))]));
    let status = status(&closed.evidence, MUTANT, &coverage, None, false);
    assert_eq!(status, Status::Survived);
}

#[test]
fn the_second_run_gives_the_result_of_a_suspect_failure() {
    let after_failure = |second: RunEnd| {
        let open = open_with_time_sensitive_test("a");
        match confirmation(open.after(failed_in("a"))).after(second) {
            MutantWork::Suspected(detected) => detected,
            work => panic!("the second run detects the mutant: {work:?}"),
        }
    };
    let coverage = Coverage::Needed(needed([(0, subset("a"))]));
    let verdict = |second: RunEnd| {
        let ControlFlow::Break(closed) = after_failure(second).judge(Usability::Usable) else {
            panic!("a usable selection closes the mutant")
        };
        let once = SuspectFailures {
            seen: 1,
            not_repeated: 0,
        };
        assert_eq!(closed.suspect_failures, once);
        status(&closed.evidence, MUTANT, &coverage, None, false)
    };
    for second in [failed_in("a"), failed_in("b"), failed()] {
        assert!(matches!(verdict(second), Status::Killed { .. }));
    }
    for second in [over(RunLimit::Steps), over(RunLimit::WallClock)] {
        assert!(matches!(verdict(second), Status::Timeout { .. }));
    }
}

#[test]
fn only_a_failure_that_processor_time_can_cause_starts_a_second_run() {
    let is_confirmed = |open: OpenMutant, end: RunEnd| match open.after(end) {
        MutantWork::Open(open) => open.purpose() == RunPurpose::Confirmation,
        MutantWork::Suspected(_) => false,
        work => panic!("{work:?}"),
    };
    let steady = || open_with_two_runs().0;
    let sensitive = || open_with_time_sensitive_test("b");
    for (open, end, expected) in [
        (steady(), failed_in("a"), false),
        (steady(), failed(), false),
        (sensitive(), failed_in("a"), false),
        (sensitive(), failed_in("b"), true),
        (sensitive(), failed(), true),
        (
            sensitive(),
            failed_in("a test that the mutant renames"),
            true,
        ),
        (steady(), over(RunLimit::WallClock), true),
        (steady(), RunEnd::NoAnswer, true),
        (sensitive(), over(RunLimit::Steps), false),
        (sensitive(), over(RunLimit::Timers), false),
        (sensitive(), over(RunLimit::NoProgress), false),
    ] {
        let case = format!("{end:?}");
        assert_eq!(is_confirmed(open, end), expected, "{case}");
    }
}

#[test]
fn a_second_run_that_loses_its_worker_stays_a_second_run() {
    let open = open_with_time_sensitive_test("a");
    let open = confirmation(open.after(failed_in("a")));
    let MutantWork::Interrupted(open) = open.after(stopped(&WorkerExit::Crashed)) else {
        panic!("the work item goes back to the queue")
    };
    assert_eq!(open.purpose(), RunPurpose::Confirmation);
    assert!(matches!(
        open.after(failed_in("a")),
        MutantWork::Suspected(_)
    ));
}
