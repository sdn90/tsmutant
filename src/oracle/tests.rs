use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::oracle::interrupt::Interrupt;
use crate::oracle::process::run_until_silent;
use crate::oracle::report::{Failure, TestRunOutcome};
use crate::oracle::vitest::exact_name_pattern;
use crate::oracle::vitest::outcome::{EndedProcess, ProcessEnd};
use crate::oracle::vitest::progress::Progress;

const TEST_FILE: &str = "/project/a.spec.ts";
const OTHER_FILE: &str = "/project/b.spec.ts";
const STDERR: &str = "text of standard error";

fn file(name: &str, status: &str, message: &str, tests: &[(&str, &str)]) -> Value {
    let tests: Vec<_> = tests
        .iter()
        .map(|(name, status)| json!({ "fullName": name, "status": status }))
        .collect();
    json!({ "name": name, "status": status, "message": message, "assertionResults": tests })
}

fn ended(end: ProcessEnd, files: &[Value], events: &[Value]) -> EndedProcess {
    let lines: String = events.iter().map(|event| format!("{event}\n")).collect();
    EndedProcess {
        end,
        report: serde_json::from_value(json!({ "testResults": files })).unwrap(),
        progress: Progress::parse(&lines).unwrap(),
        error_text: STDERR.into(),
    }
}

fn outcome(ended: &EndedProcess, test_file: &str) -> Option<TestRunOutcome> {
    let result = ended.result_of(Path::new(test_file));
    result.map(|result| result.outcome)
}

fn outcome_of_only_file(ended: &EndedProcess) -> TestRunOutcome {
    ended.result_of_only_file(Path::new(TEST_FILE)).outcome
}

fn outside_tests(message: &str) -> TestRunOutcome {
    TestRunOutcome::Fail(Failure::OutsideTests {
        message: message.into(),
    })
}

fn both_files_passed() -> [Value; 2] {
    [TEST_FILE, OTHER_FILE].map(|name| file(name, "passed", "", &[("a", "passed")]))
}

fn both_files_ended() -> Vec<Value> {
    [TEST_FILE, OTHER_FILE]
        .iter()
        .flat_map(|name| [json!({ "started": name }), json!({ "ended": name })])
        .collect()
}

#[test]
fn an_exit_code_of_failure_is_a_failure_even_if_each_test_passed() {
    let passed = [file(TEST_FILE, "passed", "", &[("a", "passed")])];
    let succeeded = ended(ProcessEnd::Succeeded, &passed, &[]);
    assert_eq!(outcome_of_only_file(&succeeded), TestRunOutcome::Pass);
    let failed = ended(ProcessEnd::Failed, &passed, &[]);
    assert_eq!(outcome_of_only_file(&failed), outside_tests(STDERR));
}

#[test]
fn a_report_without_the_test_file_is_a_failure() {
    let empty = ended(ProcessEnd::Succeeded, &[], &[]);
    assert_eq!(outcome_of_only_file(&empty), outside_tests(STDERR));
}

#[test]
fn a_failed_hook_is_a_failure_without_failed_tests() {
    let tests = [("a", "skipped"), ("b", "passed")];
    let failed = ended(
        ProcessEnd::Failed,
        &[file(TEST_FILE, "failed", "hook", &tests)],
        &[],
    );
    let result = failed.result_of_only_file(Path::new(TEST_FILE));
    assert_eq!(result.outcome, outside_tests("hook"));
    assert_eq!(result.executed, ["b"]);
}

#[test]
fn a_failure_that_no_file_explains_leaves_each_passed_file_undecided() {
    let mut events = both_files_ended();
    let without_cause = ended(ProcessEnd::Failed, &both_files_passed(), &events);
    assert_eq!(outcome(&without_cause, TEST_FILE), None);

    events.push(json!({ "unhandled": { "testFile": null, "message": "teardown" } }));
    let without_owner = ended(ProcessEnd::Failed, &both_files_passed(), &events);
    assert_eq!(outcome(&without_owner, TEST_FILE), None);
}

#[test]
fn an_unhandled_error_fails_only_the_file_that_caused_it() {
    let mut events = both_files_ended();
    events.push(json!({ "unhandled": { "testFile": TEST_FILE, "message": "late" } }));
    let failed = ended(ProcessEnd::Failed, &both_files_passed(), &events);
    assert_eq!(outcome(&failed, TEST_FILE), Some(outside_tests("late")));
    assert_eq!(outcome(&failed, OTHER_FILE), Some(TestRunOutcome::Pass));
}

#[test]
fn a_file_that_ends_its_worker_fails_although_the_report_calls_it_passed() {
    let events = [
        json!({ "started": TEST_FILE }),
        json!({ "started": OTHER_FILE }),
        json!({ "ended": OTHER_FILE }),
        json!({ "unhandled": { "testFile": null, "message": "worker exited" } }),
    ];
    let failed = ended(ProcessEnd::Failed, &both_files_passed(), &events);
    assert_eq!(outcome(&failed, TEST_FILE), Some(outside_tests(STDERR)));
    assert_eq!(outcome(&failed, OTHER_FILE), Some(TestRunOutcome::Pass));
}

#[test]
fn only_a_running_file_has_no_result_when_vitest_goes_silent() {
    let events = [
        json!({ "started": TEST_FILE }),
        json!({ "started": OTHER_FILE }),
        json!({ "ended": OTHER_FILE }),
    ];
    let silent = ended(ProcessEnd::Silent, &[], &events);
    assert_eq!(outcome(&silent, TEST_FILE), Some(TestRunOutcome::NoResult));
    assert_eq!(outcome(&silent, OTHER_FILE), None);
    assert_eq!(outcome(&silent, "/project/waiting.spec.ts"), None);
}

#[test]
fn the_name_pattern_has_no_free_special_character() {
    let names = BTreeSet::from(["a (b+c)? [d]".to_owned(), "x|y".to_owned()]);
    assert_eq!(exact_name_pattern(&names), r"^(?:a \(b\+c\)\? \[d\]|x\|y)$");
}

fn is_alive(process: &str) -> bool {
    let mut probe = Command::new("kill");
    probe
        .args(["-0", process])
        .output()
        .unwrap()
        .status
        .success()
}

#[test]
fn the_limit_also_ends_the_processes_that_the_command_started() {
    let directory = TempDir::new().unwrap();
    let file = directory.path().join("child");
    let mut command = Command::new("sh");
    command
        .args(["-c", "sleep 600 & echo $! > \"$0\"; wait"])
        .arg(&file);
    let limit = Duration::from_secs(2);
    let status = run_until_silent(limit, || 0, &Interrupt::default(), "sh", &mut command).unwrap();
    assert_eq!(status, None);
    let child = fs::read_to_string(file).unwrap();
    let started = Instant::now();
    while is_alive(child.trim()) {
        assert!(started.elapsed() < Duration::from_secs(10), "still alive");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn progress_moves_the_limit() {
    let directory = TempDir::new().unwrap();
    let file = directory.path().join("progress");
    let mut command = Command::new("sh");
    command
        .args([
            "-c",
            "for i in 1 2 3 4 5 6; do sleep 0.5; echo >> \"$0\"; done",
        ])
        .arg(&file);
    let bytes = || fs::metadata(&file).map_or(0, |file| file.len());
    let limit = Duration::from_millis(2500);
    let status = run_until_silent(limit, bytes, &Interrupt::default(), "sh", &mut command);
    assert!(status.unwrap().is_some_and(|status| status.success()));
}
