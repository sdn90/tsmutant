use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::oracle::report::{Failure, TestRunOutcome};
use crate::oracle::vitest::progress::{Progress, UnhandledError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessEnd {
    Succeeded,
    Failed,
    Silent,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FinishedFile {
    pub outcome: TestRunOutcome,
    pub executed: Vec<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonReport {
    test_results: Vec<FileResult>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileResult {
    name: PathBuf,
    status: FileStatus,
    message: String,
    assertion_results: Vec<TestResult>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum FileStatus {
    Passed,
    Failed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TestResult {
    full_name: String,
    status: TestStatus,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum TestStatus {
    Passed,
    Failed,
    Skipped,
    Pending,
    Todo,
}

pub struct EndedProcess {
    pub end: ProcessEnd,
    pub report: JsonReport,
    pub progress: Progress,
    pub error_text: String,
}

impl EndedProcess {
    pub fn result_of_only_file(&self, test_file: &Path) -> FinishedFile {
        self.result_of(test_file).unwrap_or_else(|| {
            let outcome = match self.end {
                ProcessEnd::Silent => TestRunOutcome::NoResult,
                ProcessEnd::Succeeded | ProcessEnd::Failed => outside_tests(&self.error_text),
            };
            self.finished(test_file, outcome)
        })
    }

    pub fn result_of(&self, test_file: &Path) -> Option<FinishedFile> {
        let outcome = match self.end {
            ProcessEnd::Silent if self.progress.is_running(test_file) => TestRunOutcome::NoResult,
            ProcessEnd::Silent => return None,
            ProcessEnd::Succeeded | ProcessEnd::Failed => self.outcome_after_exit(test_file)?,
        };
        Some(self.finished(test_file, outcome))
    }

    fn outcome_after_exit(&self, test_file: &Path) -> Option<TestRunOutcome> {
        let failed_tests = self.names_with(test_file, &[TestStatus::Failed]);
        if !failed_tests.is_empty() {
            return Some(TestRunOutcome::Fail(Failure::Tests { failed_tests }));
        }
        if let Some(outcome) = self.outcome_of_failed_file(test_file) {
            return Some(outcome);
        }
        if self.end == ProcessEnd::Failed {
            if let Some(error) = self.unhandled_error_of(test_file) {
                return Some(outside_tests(&error.message));
            }
            if self.progress.is_running(test_file) {
                return Some(outside_tests(&self.error_text));
            }
        }
        let is_reported = self.results_of(test_file).next().is_some();
        let failure_is_explained = self.end == ProcessEnd::Succeeded || self.explains_failure();
        (is_reported && failure_is_explained).then_some(TestRunOutcome::Pass)
    }

    fn outcome_of_failed_file(&self, test_file: &Path) -> Option<TestRunOutcome> {
        let failed = self
            .results_of(test_file)
            .find(|result| result.status == FileStatus::Failed)?;
        let message = if failed.message.is_empty() {
            self.error_text.clone()
        } else {
            failed.message.clone()
        };
        Some(TestRunOutcome::Fail(
            if failed.assertion_results.is_empty() {
                Failure::FileNotLoaded { message }
            } else {
                Failure::OutsideTests { message }
            },
        ))
    }

    fn explains_failure(&self) -> bool {
        let unfinished = &self.progress.started - &self.progress.ended;
        let without_file = self
            .progress
            .unhandled
            .iter()
            .filter(|error| error.test_file.is_none())
            .count();
        let has_failed_file = self
            .report
            .test_results
            .iter()
            .any(|result| result.status == FileStatus::Failed);
        without_file <= unfinished.len() && (has_failed_file || !self.progress.unhandled.is_empty())
    }

    fn unhandled_error_of(&self, test_file: &Path) -> Option<&UnhandledError> {
        self.progress
            .unhandled
            .iter()
            .find(|error| error.test_file.as_deref() == Some(test_file))
    }

    fn finished(&self, test_file: &Path, outcome: TestRunOutcome) -> FinishedFile {
        FinishedFile {
            outcome,
            executed: self.names_with(test_file, &[TestStatus::Passed, TestStatus::Failed]),
        }
    }

    fn names_with(&self, test_file: &Path, statuses: &[TestStatus]) -> Vec<String> {
        self.results_of(test_file)
            .flat_map(|result| &result.assertion_results)
            .filter(|test| statuses.contains(&test.status))
            .map(|test| test.full_name.clone())
            .collect()
    }

    fn results_of(&self, test_file: &Path) -> impl Iterator<Item = &FileResult> {
        self.report
            .test_results
            .iter()
            .filter(move |result| result.name == test_file)
    }
}

fn outside_tests(message: &str) -> TestRunOutcome {
    TestRunOutcome::Fail(Failure::OutsideTests {
        message: message.into(),
    })
}
