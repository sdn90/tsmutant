use std::collections::BTreeMap;
use std::fs;
use std::num::{NonZeroU32, NonZeroUsize};
use std::ops::ControlFlow;
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::baseline::cost::{ProcessorUse, RunCounts};
use crate::baseline::file::MeasuredFile;
use crate::baseline::relevance::RelevanceOfStockFiles;
use crate::baseline::routes::{StockFiles, StockReason};
use crate::baseline::run::CompletedRun;
use crate::baseline::tests::{failed as failed_test, passed as passed_test, reply, run_of};
use crate::cache::outcomes::RunOutcomes;
use crate::modules::manifest::Manifest;
use crate::mutants::id::MutantId;
use crate::schedule::budget::RunBudget;
use crate::schedule::mutants::{START_OF_STOCK_LANE, run_mutants, work_items};
use crate::schedule::plan::{RunPurpose, plan_runs};
use crate::schedule::trace::{RunTrace, TraceTiming, TracedRun};
use crate::schedule::work::{
    ClosedMutant, Detection, MutantWork, OpenMutant, RunEnd, SuspectFailures, Usability,
};
use crate::suite::file::{TestFileId, TestName};
use crate::verdict::Selection::{Covering, Whole};
use crate::verdict::{Coverage, CoveringSelection, CoveringSet, NeededFiles, Status, status};
use crate::workers::pool::{Exchange, WorkerPool};
use crate::workers::process::{WorkerExit, WorkerKind, WorkerLaunch};
use crate::workers::protocol::{
    BatchMutantResult, CountsByTest, EvidenceOutcome, EvidenceReply, ProcessState, RunLimit,
};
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

fn read_trace_lines(path: &std::path::Path) -> Vec<Value> {
    fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn streaming_trace_writes_valid_jsonl_before_drop() {
    let dir = TempDir::new().unwrap();
    let trace_path = dir.path().join("trace.jsonl");
    let mut trace = RunTrace::create(&trace_path).unwrap();
    let (open, _) = open_with_two_runs();
    let run = open.next_run();
    let timing = TraceTiming {
        worker: 0,
        started: Duration::from_millis(5),
        elapsed: Duration::from_millis(12),
        worker_start: Duration::from_millis(2),
    };
    let single = Exchange::Replied(EvidenceReply {
        request: 1,
        outcome: EvidenceOutcome::Passed,
        steps: 10,
        timers: 0,
        cpu_ms: 8.0,
        idle_ms: 4.0,
        load_ms: 3.0,
        wall_ms: 12.0,
        process: ProcessState::Clean,
        observed: None,
    });
    trace.push(TracedRun::new(run, RunPurpose::Evidence, timing, &single));

    let first = read_trace_lines(&trace_path);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["mode"], "single");
    assert_eq!(first[0]["mutant"], 1);
    assert_eq!(first[0]["file"], 0);
    assert_eq!(first[0]["selection"], "covering");
    assert_eq!(first[0]["isConfirmation"], false);
    assert_eq!(first[0]["outcome"], "passed");

    let batch_reply = Exchange::Replied(crate::workers::protocol::EvidenceBatchReply {
        request: 2,
        results: vec![BatchMutantResult {
            mutant: NonZeroU32::MIN,
            outcome: Some(EvidenceOutcome::Passed),
            steps: 7,
        }],
        cpu_ms: 6.0,
        idle_ms: 1.0,
        load_ms: 2.0,
        wall_ms: 7.0,
        process: ProcessState::Clean,
        observed: None,
    });
    let result = match &batch_reply {
        Exchange::Replied(reply) => reply.results.first(),
        _ => unreachable!(),
    };
    trace.push(TracedRun::from_batch(
        run,
        RunPurpose::Evidence,
        timing,
        &batch_reply,
        result,
    ));

    let second = read_trace_lines(&trace_path);
    assert_eq!(second.len(), 2);
    assert_eq!(second[1]["mode"], "batch");
    assert_eq!(second[1]["outcome"], "passed");
    assert_eq!(second[1]["steps"], 7);
    assert!(trace.take_error().is_none());
}

#[test]
fn visit_and_batch_emit_trace_and_trip_per_file_breaker_on_zero_executed() {
    let dir = TempDir::new().unwrap();
    let commands_log = dir.path().join("commands.jsonl");
    let worker_script = dir.path().join("fake-worker.mjs");
    fs::write(
        &worker_script,
        r#"import fs from 'node:fs';
import net from 'node:net';
import readline from 'node:readline';

const portArg = process.argv.find((arg) => arg.startsWith('--port='));
const port = Number(portArg.slice('--port='.length));
const logPath = process.argv.find((arg) => arg.startsWith('--instrumented-source=')).slice('--instrumented-source='.length);

const socket = net.createConnection({ host: '127.0.0.1', port }, () => {
  socket.write(JSON.stringify({ kind: 'ready' }) + '\n');
});
const rl = readline.createInterface({ input: socket });
rl.on('line', async (line) => {
  const cmd = JSON.parse(line);
  fs.appendFileSync(logPath, JSON.stringify({ kind: cmd.kind, file: cmd.file, count: (cmd.trials ?? cmd.mutants ?? []).length }) + '\n');
  if (cmd.kind === 'visit') {
    if (cmd.file === 0) {
      await new Promise((resolve) => setTimeout(resolve, 40));
      socket.write(JSON.stringify({
        kind: 'visit',
        request: cmd.request,
        trials: cmd.trials.map((trial) => ({
          mutant: trial.mutant,
          outcome: { kind: 'needs-separate-load', reason: 'mock fallback' },
          steps: 5,
          wallMs: 1.0,
        })),
        cpuMs: 2.0,
        idleMs: 38.0,
        loadMs: 1.0,
        wallMs: 40.0,
        process: { kind: 'clean' },
      }) + '\n');
    } else {
      socket.write(JSON.stringify({
        kind: 'visit',
        request: cmd.request,
        trials: cmd.trials.map((trial) => ({
          mutant: trial.mutant,
          outcome: { kind: 'passed' },
          steps: 9,
          wallMs: 2.0,
        })),
        cpuMs: 2.0,
        idleMs: 0.0,
        loadMs: 1.0,
        wallMs: 6.0,
        process: { kind: 'clean' },
      }) + '\n');
    }
  } else if (cmd.kind === 'evidence-batch') {
    socket.write(JSON.stringify({
      kind: 'evidence-batch',
      request: cmd.request,
      results: cmd.mutants.map((item) => ({
        mutant: item.mutant,
        outcome: { kind: 'passed' },
        steps: 11,
      })),
      cpuMs: 3.0,
      idleMs: 1.0,
      loadMs: 2.0,
      wallMs: 8.0,
      process: { kind: 'clean' },
    }) + '\n');
  }
});
"#,
    )
    .unwrap();

    let mut pool = WorkerPool::new(NonZeroUsize::MIN, dir.path());
    pool.add_run_loop(WorkerLaunch {
        program: worker_script,
        build: dir.path().to_path_buf(),
        kind: WorkerKind::Stock {
            instrumented_source: commands_log.clone(),
        },
    });

    let measured = BTreeMap::from([
        (TestFileId(0), measured(&[("a", 1, 10)], 1)),
        (TestFileId(1), measured(&[("b", 1, 10)], 1)),
    ]);
    let stock = StockFiles::from_iter([
        (TestFileId(0), StockReason::Chosen),
        (TestFileId(1), StockReason::Chosen),
    ]);
    let mut coverage = BTreeMap::new();
    for id in 1..=35 {
        coverage.insert(
            MutantId(NonZeroU32::new(id).unwrap()),
            Coverage::Needed(needed([(0, CoveringSet::Whole)])),
        );
    }
    for id in 36..=38 {
        coverage.insert(
            MutantId(NonZeroU32::new(id).unwrap()),
            Coverage::Needed(needed([(1, CoveringSet::Whole)])),
        );
    }

    let trace_path = dir.path().join("trace.jsonl");
    let trace = RunTrace::create(&trace_path).unwrap();
    let mut finished = run_mutants(
        &mut pool,
        &coverage,
        &measured,
        &stock,
        &RelevanceOfStockFiles::default(),
        &RunOutcomes::default(),
        trace,
    )
    .unwrap();
    assert!(finished.trace.take_error().is_none());
    assert_eq!(finished.mutants.len(), 38);

    let commands: Vec<Value> = fs::read_to_string(&commands_log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let file0_visits: Vec<_> = commands
        .iter()
        .filter(|cmd| cmd["kind"] == "visit" && cmd["file"] == 0)
        .collect();
    let file1_visits: Vec<_> = commands
        .iter()
        .filter(|cmd| cmd["kind"] == "visit" && cmd["file"] == 1)
        .collect();
    assert_eq!(file0_visits.len(), 1);
    assert_eq!(file0_visits[0]["count"], 32);
    assert_eq!(file1_visits.len(), 1);
    assert_eq!(file1_visits[0]["count"], 3);

    let traced = read_trace_lines(&trace_path);
    let file0_visit_lines: Vec<_> = traced
        .iter()
        .filter(|line| line["mode"] == "visit" && line["file"] == 0)
        .collect();
    let file1_visit_lines: Vec<_> = traced
        .iter()
        .filter(|line| line["mode"] == "visit" && line["file"] == 1)
        .collect();
    let file0_batch_lines: Vec<_> = traced
        .iter()
        .filter(|line| line["mode"] == "batch" && line["file"] == 0)
        .collect();
    assert_eq!(file0_visit_lines.len(), 32);
    assert!(
        file0_visit_lines
            .iter()
            .all(|line| line["outcome"] == "needs-separate-load")
    );
    assert_eq!(file1_visit_lines.len(), 3);
    assert!(
        file1_visit_lines
            .iter()
            .all(|line| line["outcome"] == "passed")
    );
    assert_eq!(file0_batch_lines.len(), 35);
    assert!(
        file0_batch_lines
            .iter()
            .all(|line| line["outcome"] == "passed")
    );

    let visit0_elapsed_ms = file0_visit_lines[0]["elapsedMs"].as_f64().unwrap();
    assert!(visit0_elapsed_ms >= 35.0, "{visit0_elapsed_ms}");
    let total_worker_ms = finished.totals.worker.as_secs_f64() * 1000.0;
    assert!(
        total_worker_ms >= visit0_elapsed_ms,
        "{total_worker_ms} < {visit0_elapsed_ms}"
    );
}

#[test]
fn after_whole_visit_closes_on_failure_and_satisfies_both_keys_on_pass() {
    let files = BTreeMap::from([(TestFileId(0), measured(&[("a", 1, 10), ("b", 1, 10)], 1))]);
    let runs = plan_runs(
        MUTANT,
        &needed([(0, subset("a"))]),
        &files,
        &StockFiles::from_iter([(TestFileId(0), StockReason::Chosen)]),
        &RelevanceOfStockFiles::default(),
    );
    let open = OpenMutant::new(MUTANT, runs).unwrap();
    assert!(open.is_promotable_to_whole());

    let MutantWork::Closed(passed) = open.after_whole_visit(RunEnd::Outcome(EvidenceOutcome::Passed))
    else {
        panic!("expected closed on pass");
    };
    assert_eq!(passed.detection, None);
    let cov = Coverage::Needed(needed([(0, subset("a"))]));
    assert_eq!(status(&passed.evidence, MUTANT, &cov, None, false), Status::Survived);

    let runs = plan_runs(
        MUTANT,
        &needed([(0, subset("a"))]),
        &files,
        &StockFiles::from_iter([(TestFileId(0), StockReason::Chosen)]),
        &RelevanceOfStockFiles::default(),
    );
    let open = OpenMutant::new(MUTANT, runs).unwrap();
    let MutantWork::Closed(failed) = open.after_whole_visit(RunEnd::Outcome(EvidenceOutcome::Failed {
        test: Some("b".into()),
        message: "boom".into(),
    })) else {
        panic!("expected direct whole close without suspected check");
    };
    assert!(matches!(failed.detection, Some(Detection::Failure { .. })));
    assert!(matches!(
        status(&failed.evidence, MUTANT, &cov, None, false),
        Status::Killed { witness } if witness.selection == Whole
    ));
}

#[test]
fn multi_pass_scheduling_batches_post_fast_stock_runs_into_visit() {
    let dir = TempDir::new().unwrap();
    let commands_log = dir.path().join("commands.jsonl");
    let worker_script = dir.path().join("fake-worker.mjs");
    fs::write(
        &worker_script,
        format!(
            r#"
import fs from 'node:fs';
import {{ connect }} from 'node:net';
import {{ createInterface }} from 'node:readline';
const logPath = {log:?};
const port = process.argv.find((option) => option.startsWith('--port=')).slice(7);
const socket = connect(Number(port), '127.0.0.1');
socket.write('{{ "kind": "ready" }}\n');
for await (const line of createInterface({{ input: socket }})) {{
  const cmd = JSON.parse(line);
  fs.appendFileSync(logPath, JSON.stringify({{ kind: cmd.kind, file: cmd.file, count: cmd.trials?.length ?? 1, startBefores: cmd.trials?.map((t) => t.startBefore ?? null) ?? [] }}) + '\n');
  if (cmd.kind === 'evidence') {{
    socket.write(JSON.stringify({{
      kind: 'evidence',
      request: cmd.request,
      outcome: {{ kind: 'passed' }},
      steps: 1,
      timers: 0,
      cpuMs: 1.0,
      idleMs: 0.0,
      loadMs: 1.0,
      wallMs: 2.0,
      process: {{ kind: 'clean' }},
    }}) + '\n');
  }} else if (cmd.kind === 'visit') {{
    socket.write(JSON.stringify({{
      kind: 'visit',
      request: cmd.request,
      trials: cmd.trials.map((trial) => ({{
        mutant: trial.mutant,
        outcome: {{ kind: 'passed' }},
        steps: 5,
        wallMs: 2.0,
      }})),
      cpuMs: 2.0,
      idleMs: 0.0,
      loadMs: 1.0,
      wallMs: 6.0,
      process: {{ kind: 'clean' }},
    }}) + '\n');
  }}
}}
"#,
            log = commands_log.to_str().unwrap()
        ),
    )
    .unwrap();

    let mut pool = WorkerPool::new(NonZeroUsize::MIN, dir.path());
    pool.add_run_loop(WorkerLaunch {
        program: worker_script.clone(),
        build: dir.path().to_path_buf(),
        kind: WorkerKind::Fast {
            settings: dir.path().to_path_buf(),
        },
    });
    pool.add_run_loop(WorkerLaunch {
        program: worker_script,
        build: dir.path().to_path_buf(),
        kind: WorkerKind::Stock {
            instrumented_source: dir.path().to_path_buf(),
        },
    });

    let measured = BTreeMap::from([
        (TestFileId(0), measured_with_reach(&[1, 2, 3], &[("fast-a", 1, 10, 0)], 1)),
        (TestFileId(1), measured_with_reach(&[1, 2, 3], &[("first", 1, 10, 0), ("second", 1, 10, 0)], 1)),
    ]);
    let stock = StockFiles::from_iter([(TestFileId(1), StockReason::Chosen)]);
    let mut coverage = BTreeMap::new();
    for id in 1..=3 {
        coverage.insert(
            MutantId(NonZeroU32::new(id).unwrap()),
            Coverage::Needed(needed([
                (0, CoveringSet::Whole),
                (1, CoveringSet::Subset(vec!["second".into()])),
            ])),
        );
    }

    let finished = run_mutants(
        &mut pool,
        &coverage,
        &measured,
        &stock,
        &RelevanceOfStockFiles::default(),
        &RunOutcomes::default(),
        RunTrace::default(),
    )
    .unwrap();
    assert_eq!(finished.mutants.len(), 3);

    let commands: Vec<Value> = fs::read_to_string(&commands_log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let stock_visits: Vec<_> = commands
        .iter()
        .filter(|cmd| cmd["kind"] == "visit" && cmd["file"] == 1)
        .collect();
    let stock_singles: Vec<_> = commands
        .iter()
        .filter(|cmd| cmd["kind"] == "evidence" && cmd["file"] == 1)
        .collect();
    assert_eq!(stock_visits.len(), 1);
    assert_eq!(stock_visits[0]["count"], 3);
    assert_eq!(
        stock_visits[0]["startBefores"],
        json!(["first", "first", "first"])
    );
    assert_eq!(stock_singles.len(), 0);
}
