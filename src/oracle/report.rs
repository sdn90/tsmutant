use std::num::NonZeroU32;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::modules::manifest::{ModuleId, MutantRecord};

pub struct OracleReport {
    pub run: OracleRun,
    pub mutants: Vec<MutantReport>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OracleRun {
    pub root: PathBuf,
    pub checkout: Option<Checkout>,
    pub vitest_version: String,
    pub node_version: String,
    pub mutate: Vec<String>,
    pub jobs: usize,
    pub limit_seconds: u64,
    pub baseline_ms: u64,
    pub test_files_with_unsupported_imports: Vec<ModuleId>,
}

impl OracleReport {
    pub fn summary(&self) -> String {
        let outcomes = |wanted: fn(&TestRunOutcome) -> bool| {
            let runs = self
                .mutants
                .iter()
                .filter_map(|mutant| match &mutant.evidence {
                    MutantEvidence::Runs(runs) => Some(runs),
                    MutantEvidence::Unparsable(_) => None,
                });
            runs.flatten().filter(|run| wanted(&run.outcome)).count()
        };
        format!(
            "{} mutants, test file runs: {} pass, {} fail, {} no result",
            self.mutants.len(),
            outcomes(|outcome| matches!(outcome, TestRunOutcome::Pass)),
            outcomes(|outcome| matches!(outcome, TestRunOutcome::Fail(_))),
            outcomes(|outcome| matches!(outcome, TestRunOutcome::NoResult))
        )
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Checkout {
    pub commit: String,
    pub dirty: bool,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MutantReport {
    #[serde(flatten)]
    pub mutant: MutantRecord,
    pub wall_ms: u64,
    #[serde(flatten)]
    pub evidence: MutantEvidence,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MutantEvidence {
    Runs(Vec<TestRunReport>),
    Unparsable(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestRunReport {
    pub test_file: ModuleId,
    pub named_tests: Option<NamedTests>,
    #[serde(flatten)]
    pub outcome: TestRunOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedTests {
    pub requested: Vec<String>,
    pub shared: Vec<String>,
    pub missing: Vec<String>,
    pub without_mutant: TestRunOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum TestRunOutcome {
    Pass,
    Fail(Failure),
    NoResult,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "cause",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Failure {
    Tests { failed_tests: Vec<String> },
    FileNotLoaded { message: String },
    OutsideTests { message: String },
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RequestedTests {
    pub mutant: NonZeroU32,
    pub test_file: PathBuf,
    pub tests: Vec<String>,
}
