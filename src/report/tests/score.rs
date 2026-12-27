use crate::report::document::ReportedStatus::{
    self, CompileError, Ignored, Killed, NoCoverage, Pending, RuntimeError, Survived, Timeout,
};
use crate::report::score::{ScoreGate, StatusCounts};

fn counts(statuses: &[(ReportedStatus, usize)]) -> StatusCounts {
    statuses
        .iter()
        .flat_map(|&(status, count)| std::iter::repeat_n(status, count))
        .collect()
}

fn min_score(percent: &str) -> ScoreGate {
    ScoreGate {
        min_score: Some(percent.parse().unwrap()),
        fail_on_survivors: false,
    }
}

const FAIL_ON_SURVIVORS: ScoreGate = ScoreGate {
    min_score: None,
    fail_on_survivors: true,
};

#[test]
fn a_timeout_counts_as_detected_and_no_coverage_as_undetected() {
    let counts = counts(&[(Killed, 2), (Timeout, 1), (Survived, 3), (NoCoverage, 2)]);
    assert_eq!(counts.score().percent(), 37.5);
}

#[test]
fn mutants_without_a_verdict_do_not_change_the_score() {
    let no_verdict = [
        (CompileError, 1),
        (RuntimeError, 2),
        (Ignored, 3),
        (Pending, 4),
    ];
    let with_verdict = [(Killed, 1), (Survived, 1)];
    let all = counts(&[&with_verdict[..], &no_verdict].concat());
    assert_eq!(all.score(), counts(&with_verdict).score());
    assert_eq!(counts(&no_verdict).score().percent(), 100.0);
}

#[test]
fn a_run_without_mutants_passes_the_strictest_gate() {
    let gate = ScoreGate {
        fail_on_survivors: true,
        ..min_score("100")
    };
    assert_eq!(gate.check(&counts(&[])), Ok(()));
}

#[test]
fn a_score_equal_to_each_whole_minimum_passes_and_one_less_detected_mutant_fails() {
    for percent in 1..=100 {
        let gate = min_score(&percent.to_string());
        let equal = counts(&[(Killed, percent), (Survived, 100 - percent)]);
        assert_eq!(gate.check(&equal), Ok(()), "{percent}");
        let below = counts(&[(Killed, percent - 1), (Survived, 101 - percent)]);
        assert!(gate.check(&below).is_err(), "{percent}");
    }
}

#[test]
fn a_shown_score_never_rounds_up_to_the_minimum_that_it_misses() {
    let almost = counts(&[(Killed, 79_999), (Survived, 20_001)]);
    let failure = min_score("80").check(&almost).unwrap_err();
    assert_eq!(
        failure.to_string(),
        "the mutation score 79.99% is below the minimum of 80%"
    );
}

#[test]
fn survivors_and_mutants_without_coverage_each_fail_the_survivor_gate() {
    let detected = [(Killed, 9), (Timeout, 1), (Ignored, 1)];
    assert_eq!(FAIL_ON_SURVIVORS.check(&counts(&detected)), Ok(()));
    for undetected in [Survived, NoCoverage] {
        let counts = counts(&[&detected[..], &[(undetected, 1)]].concat());
        assert!(FAIL_ON_SURVIVORS.check(&counts).is_err(), "{undetected:?}");
    }
}

#[test]
fn the_failure_names_each_missed_requirement() {
    let gate = ScoreGate {
        fail_on_survivors: true,
        ..min_score("62.5")
    };
    let failure = gate
        .check(&counts(&[(Killed, 1), (Survived, 1), (NoCoverage, 1)]))
        .unwrap_err();
    assert_eq!(
        failure.to_string(),
        "the mutation score 33.33% is below the minimum of 62.5%; \
         no test detects 2 mutants: 1 survived, 1 have no coverage"
    );
}
