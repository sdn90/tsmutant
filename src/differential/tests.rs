use std::path::Path;

use serde_json::{Value, json};

use crate::differential::check::{
    Check, Finding, check_covering_tests, check_whole_files, is_same_mutant,
};
use crate::differential::run_report::{RunMutant, RunReport};
use crate::oracle::report::{MutantReport, RequestedTests};

fn run_mutant(status: &str, witness: &Value) -> RunMutant {
    let report = json!({
        "config": { "excludedTestFiles": {} },
        "files": { "src/a.ts": { "mutants": [{
            "id": "7", "mutatorName": "M", "replacement": "r", "status": status,
            "location": { "start": { "line": 3, "column": 1 } },
            "coveredBy": ["0", "1", "2"], "witness": witness,
        }] } },
        "testFiles": {
            "a.spec.ts": { "tests": [
                { "id": "0", "name": "group > adds" },
                { "id": "1", "name": "group > adds #2" },
                { "id": "2", "name": "issue #2" },
            ] },
        },
    });
    let mut report = RunReport::parse(&report.to_string()).unwrap();
    report.mutants.pop_first().unwrap().1
}

fn detected() -> RunMutant {
    run_mutant("Killed", &json!({ "testFile": "a.spec.ts" }))
}

fn oracle_mutant(evidence: &Value) -> MutantReport {
    let mut report = json!({
        "id": 7, "module": "/project/src/a.ts", "mutator": "M", "replacement": "r",
        "start": 0, "end": 1, "wallMs": 0,
    });
    let fields = report.as_object_mut().unwrap();
    fields.extend(evidence.as_object().unwrap().clone());
    serde_json::from_value(report).unwrap()
}

fn oracle_runs(results: &[&str]) -> MutantReport {
    let runs: Vec<_> = results
        .iter()
        .map(|result| match *result {
            "fail" => {
                json!({ "testFile": "/project/a.spec.ts", "namedTests": null,
                    "result": "fail", "cause": "tests", "failedTests": ["x"] })
            }
            other => {
                json!({ "testFile": "/project/a.spec.ts", "namedTests": null, "result": other })
            }
        })
        .collect();
    oracle_mutant(&json!({ "runs": runs }))
}

fn settled(run: &RunMutant, oracle: &MutantReport) -> Finding {
    match check_whole_files(run, oracle) {
        Check::Settled(finding) => finding,
        Check::NeedsCoveringTests(request) => panic!("{request:?}"),
    }
}

#[test]
fn an_undetected_mutant_must_pass_in_each_file() {
    for status in ["Survived", "NoCoverage"] {
        let run = run_mutant(status, &Value::Null);
        for passes in [&["pass", "pass"][..], &[]] {
            assert_eq!(settled(&run, &oracle_runs(passes)), Finding::AllFilesPass);
        }
        for bad in ["fail", "noResult"] {
            let oracle = oracle_runs(&["pass", bad]);
            assert_eq!(settled(&run, &oracle), Finding::SurvivorFails);
        }
    }
}

#[test]
fn a_detected_mutant_needs_one_file_without_a_pass() {
    for bad in ["fail", "noResult"] {
        let oracle = oracle_runs(&["pass", bad]);
        assert_eq!(settled(&detected(), &oracle), Finding::SomeFileFails);
    }
}

#[test]
fn a_detected_mutant_that_passes_is_checked_with_the_covering_tests_of_its_witness() {
    let request = RequestedTests {
        mutant: 7.try_into().unwrap(),
        test_file: "a.spec.ts".into(),
        tests: vec!["group adds".into(), "issue #2".into()],
    };
    assert_eq!(
        check_whole_files(&detected(), &oracle_runs(&["pass"])),
        Check::NeedsCoveringTests(request)
    );
}

#[test]
fn a_mutant_without_a_verdict_on_one_side_is_not_compared() {
    let unparsable = oracle_mutant(&json!({ "unparsable": "syntax" }));
    assert_eq!(settled(&detected(), &unparsable), Finding::NotComparable);
    let pending = run_mutant("Pending", &Value::Null);
    let failed = oracle_runs(&["fail"]);
    assert_eq!(settled(&pending, &failed), Finding::NotComparable);
}

#[test]
fn a_mutant_that_is_not_checked_makes_no_claim() {
    let not_checked = run_mutant("Ignored", &Value::Null);
    for result in ["pass", "fail"] {
        let finding = settled(&not_checked, &oracle_runs(&[result]));
        assert_eq!(finding, Finding::NoClaim);
        assert!(!finding.is_difference());
        let text = finding.to_string();
        for cause in ["excluded", "known failing tests"] {
            assert!(text.contains(cause), "{text}");
        }
    }
}

#[test]
fn covering_tests_count_only_if_they_pass_without_the_mutant() {
    let finding = |result: &str, without_mutant: &str| {
        let outcome = |result: &str| match result {
            "fail" => json!({ "result": "fail", "cause": "tests", "failedTests": [] }),
            other => json!({ "result": other }),
        };
        let mut run = outcome(result);
        run["testFile"] = json!("/project/a.spec.ts");
        run["namedTests"] = json!({
            "requested": [], "shared": [], "missing": [], "withoutMutant": outcome(without_mutant)
        });
        check_covering_tests(&serde_json::from_value(run).unwrap())
    };
    assert_eq!(finding("pass", "pass"), Finding::DetectedPasses);
    assert_eq!(finding("fail", "pass"), Finding::CoveringTestsFail);
    assert_eq!(finding("noResult", "pass"), Finding::CoveringTestsFail);
    assert_eq!(
        finding("fail", "fail"),
        Finding::CoveringTestsFailWithoutMutant
    );
}

#[test]
fn two_reports_must_describe_the_same_mutant() {
    let oracle = oracle_runs(&["pass"]);
    assert!(is_same_mutant(&detected(), &oracle, Path::new("/project")));
    let mut other = detected();
    other.replacement = "s".into();
    assert!(!is_same_mutant(&other, &oracle, Path::new("/project")));
}
