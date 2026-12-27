use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::num::NonZeroU32;
use std::path::Path;

use serde::Serialize;

use crate::baseline::routes::{FileRoute, StockReason};
use crate::baseline::run::KnownFailures;
use crate::modules::manifest::{ModuleId, MutantRecord};
use crate::mutants::id::MutantId;
use crate::report::position::{Position, SourceLines};
use crate::report::results::{PhaseTimes, RunResults};
use crate::schedule::work::Detection;
use crate::suite::file::{TestFileId, TestName};
use crate::verdict::{Coverage, CoveringSet, IncompleteFiles, Selection, Status};
use crate::workers::protocol::RunLimit;

const SCHEMA_VERSION: &str = "2.0";
const SAME_VALUE: &str = "the mutant has the original value at each evaluation in the tests";
const THRESHOLDS: Thresholds = Thresholds { high: 80, low: 60 };

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report<'r> {
    schema_version: &'static str,
    thresholds: Thresholds,
    project_root: &'r Path,
    framework: Framework,
    performance: Performance,
    config: Config<'r>,
    files: BTreeMap<&'r str, SourceFile<'r>>,
    test_files: BTreeMap<&'r str, TestFile<'r>>,
}

#[derive(Debug, Serialize)]
struct Thresholds {
    high: u32,
    low: u32,
}

#[derive(Debug, Serialize)]
struct Framework {
    name: &'static str,
    version: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Performance {
    setup: u128,
    initial_run: u128,
    mutation: u128,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Config<'r> {
    excluded_test_files: BTreeMap<&'r str, String>,
    known_failing_tests: BTreeMap<&'r str, &'r KnownFailures>,
    test_file_loops: BTreeMap<&'r str, TestFileLoop<'r>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    changed_lines: Option<ChangedLines<'r>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    chosen_mutants: Option<Vec<NonZeroU32>>,
}

#[derive(Debug, Serialize)]
#[serde(
    tag = "runLoop",
    rename_all = "lowercase",
    rename_all_fields = "camelCase"
)]
enum TestFileLoop<'r> {
    Fast,
    Stock {
        #[serde(skip_serializing_if = "Option::is_none")]
        refused_by_fast_loop: Option<&'r str>,
    },
}

impl<'r> TestFileLoop<'r> {
    fn of(route: &'r FileRoute) -> Option<Self> {
        match route {
            FileRoute::Fast => Some(Self::Fast),
            FileRoute::Stock(reason) => Some(Self::Stock {
                refused_by_fast_loop: match reason {
                    StockReason::Chosen => None,
                    StockReason::RefusedByFastLoop(reason) => Some(reason),
                },
            }),
            FileRoute::Excluded(_) => None,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChangedLines<'r> {
    since: &'r str,
    tested_mutants: usize,
    mutants_in_all_lines: usize,
}

impl<'r> ChangedLines<'r> {
    fn of(results: &'r RunResults) -> Option<Self> {
        let scope = &results.scope;
        scope.changed_since.as_deref().map(|since| Self {
            since,
            tested_mutants: results.statuses.len(),
            mutants_in_all_lines: scope.mutants_in_all_lines,
        })
    }
}

#[derive(Debug, Serialize)]
struct SourceFile<'r> {
    language: &'static str,
    source: String,
    mutants: Vec<ReportedMutant<'r>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportedMutant<'r> {
    id: String,
    mutator_name: &'r str,
    replacement: &'r str,
    location: Location,
    status: ReportedStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    status_reason: Option<String>,
    covered_by: Vec<String>,
    killed_by: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    witness: Option<Witness<'r>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Witness<'r> {
    test_file: &'r str,
    selection: WitnessSelection,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum WitnessSelection {
    Covering,
    Whole,
}

impl<'r> Witness<'r> {
    fn of(status: &Status, results: &'r RunResults) -> Option<Self> {
        let (Status::Killed { witness } | Status::Timeout { witness }) = status else {
            return None;
        };
        Some(Self {
            test_file: results.test_file_path(witness.file),
            selection: match witness.selection {
                Selection::Covering => WitnessSelection::Covering,
                Selection::Whole => WitnessSelection::Whole,
            },
        })
    }
}

#[derive(Debug, Serialize)]
struct Location {
    start: Position,
    end: Position,
}

#[derive(Debug, Serialize)]
struct TestFile<'r> {
    tests: Vec<Test<'r>>,
}

#[derive(Debug, Serialize)]
struct Test<'r> {
    id: String,
    name: &'r str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum ReportedStatus {
    Killed,
    Timeout,
    Survived,
    NoCoverage,
    CompileError,
    RuntimeError,
    Ignored,
    Pending,
}

impl From<&Status> for ReportedStatus {
    fn from(status: &Status) -> Self {
        match status {
            Status::Invalid => Self::CompileError,
            Status::NoCoverage => Self::NoCoverage,
            Status::Killed { .. } => Self::Killed,
            Status::Timeout { .. } => Self::Timeout,
            Status::Survived => Self::Survived,
            Status::NotChecked { .. } => Self::Ignored,
            Status::Flaky => Self::RuntimeError,
            Status::Pending => Self::Pending,
        }
    }
}

impl<'r> Report<'r> {
    pub fn new(results: &'r RunResults, times: PhaseTimes) -> io::Result<Self> {
        let tests = TestNumbers::new(results);
        let mut mutants: BTreeMap<&ModuleId, Vec<&MutantRecord>> = BTreeMap::new();
        let is_tested =
            |mutant: &&MutantRecord| results.statuses.contains_key(&MutantId(mutant.id));
        for mutant in results.manifest.mutants.iter().filter(is_tested) {
            mutants.entry(&mutant.module).or_default().push(mutant);
        }
        let files = mutants
            .into_iter()
            .map(|(module, mutants)| {
                let source = fs::read_to_string(module.path())?;
                let lines = SourceLines::new(&source);
                let mutants = mutants
                    .into_iter()
                    .map(|mutant| ReportedMutant::new(mutant, results, &tests, &lines))
                    .collect();
                let file = SourceFile {
                    language: language_of(module.path()),
                    source,
                    mutants,
                };
                Ok((results.path_in_project(module.path()), file))
            })
            .collect::<io::Result<_>>()?;
        let excluded_test_files = results
            .baseline
            .excluded()
            .map(|(file, reason)| (results.test_file_path(file), reason.to_string()))
            .collect();
        let known_failing_tests = results
            .baseline
            .files_with_known_failures()
            .map(|(file, failures)| (results.test_file_path(file), failures))
            .collect();
        let test_file_loops = results
            .baseline
            .routes()
            .filter_map(|(file, route)| {
                Some((results.test_file_path(file), TestFileLoop::of(route)?))
            })
            .collect();
        Ok(Self {
            schema_version: SCHEMA_VERSION,
            thresholds: THRESHOLDS,
            project_root: &results.manifest.root,
            framework: Framework {
                name: env!("CARGO_PKG_NAME"),
                version: env!("CARGO_PKG_VERSION"),
            },
            performance: Performance {
                setup: (times.settings + times.build).as_millis(),
                initial_run: times.baseline.as_millis(),
                mutation: times.mutants.as_millis(),
            },
            config: Config {
                excluded_test_files,
                known_failing_tests,
                test_file_loops,
                changed_lines: ChangedLines::of(results),
                chosen_mutants: results
                    .scope
                    .chosen
                    .as_ref()
                    .map(|chosen| chosen.iter().map(|mutant| mutant.0).collect()),
            },
            files,
            test_files: tests.files(results),
        })
    }
}

struct TestNumbers<'r>(BTreeMap<TestFileId, BTreeMap<&'r TestName, usize>>);

impl<'r> TestNumbers<'r> {
    fn new(results: &'r RunResults) -> Self {
        let mut numbers = 0..;
        let files = &results.baseline.measured;
        Self(
            files
                .iter()
                .map(|(&file, measured)| {
                    (
                        file,
                        measured.tests().into_iter().zip(&mut numbers).collect(),
                    )
                })
                .collect(),
        )
    }

    fn files(&self, results: &'r RunResults) -> BTreeMap<&'r str, TestFile<'r>> {
        let described = |tests: &BTreeMap<&'r TestName, usize>| TestFile {
            tests: tests
                .iter()
                .map(|(name, number)| Test {
                    id: number.to_string(),
                    name: name.as_str(),
                })
                .collect(),
        };
        self.0
            .iter()
            .map(|(&file, tests)| (results.test_file_path(file), described(tests)))
            .collect()
    }

    fn id(&self, file: TestFileId, test: &TestName) -> Option<String> {
        self.0.get(&file)?.get(test).map(usize::to_string)
    }

    fn covering(&self, coverage: &Coverage) -> Vec<String> {
        let Coverage::Needed(files) = coverage else {
            return vec![];
        };
        files
            .iter()
            .flat_map(|(file, covering)| match covering {
                CoveringSet::Whole => self.0[&file].values().map(usize::to_string).collect(),
                CoveringSet::Subset(tests) | CoveringSet::ReachingOnly(tests) => tests
                    .iter()
                    .filter_map(|test| self.id(file, test))
                    .collect::<Vec<_>>(),
            })
            .collect()
    }
}

impl<'r> ReportedMutant<'r> {
    fn new(
        record: &'r MutantRecord,
        results: &'r RunResults,
        tests: &TestNumbers<'_>,
        lines: &SourceLines<'_>,
    ) -> Self {
        let mutant = MutantId(record.id);
        let coverage = &results.coverage[&mutant];
        let status = &results.statuses[&mutant];
        let closed = results.closed.get(&mutant);
        let detection = closed.and_then(|closed| closed.detection.as_ref());
        let killed_by = match (status, detection) {
            (
                Status::Killed { witness },
                Some(Detection::Failure {
                    test: Some(test), ..
                }),
            ) => tests.id(witness.file, test).into_iter().collect(),
            _ => vec![],
        };
        let status_reason = match (status, coverage, detection) {
            (Status::NotChecked { incomplete }, _, _) => {
                Some(describe_incomplete(incomplete, results))
            }
            (_, Coverage::NeverDiffers, _) => Some(SAME_VALUE.into()),
            (_, _, Some(detection)) => Some(describe(detection)),
            (_, _, None) => closed
                .map(|closed| closed.undecided.join("\n"))
                .filter(|reasons| !reasons.is_empty()),
        };
        Self {
            id: record.id.to_string(),
            mutator_name: &record.mutator,
            replacement: &record.replacement,
            location: Location {
                start: lines.position(record.start_byte),
                end: lines.position(record.end_byte),
            },
            status: status.into(),
            status_reason,
            covered_by: tests.covering(coverage),
            killed_by,
            witness: Witness::of(status, results),
        }
    }
}

fn describe_incomplete(incomplete: &IncompleteFiles, results: &RunResults) -> String {
    let lines: Vec<_> = incomplete
        .iter()
        .map(|file| {
            let path = results.test_file_path(file);
            if let Some(reason) = results.baseline.exclusion_of(file) {
                return format!("not checked: the test file {path} is excluded: {reason}");
            }
            let failures = results.baseline.measured[&file].known_failures();
            let tests: Vec<_> = failures.keys().map(TestName::as_str).collect();
            format!(
                "not checked: the test file {path} has tests that fail without a mutant: \"{}\"",
                tests.join("\", \"")
            )
        })
        .collect();
    lines.join("\n")
}

fn describe(detection: &Detection) -> String {
    match detection {
        Detection::Failure { message, .. } => message.clone(),
        Detection::OverBudget(RunLimit::Steps) => "the run passed its step budget".into(),
        Detection::OverBudget(RunLimit::Timers) => "the run passed its timer budget".into(),
        Detection::OverBudget(RunLimit::WallClock) => "the run passed its time limit".into(),
        Detection::OverBudget(RunLimit::NoProgress) => {
            "the run waits for something that cannot happen".into()
        }
        Detection::NoAnswer => "the worker gave no answer in time".into(),
    }
}

fn language_of(path: &Path) -> &'static str {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some("ts" | "mts" | "cts") => "typescript",
        Some("tsx") => "tsx",
        Some("jsx") => "jsx",
        _ => "javascript",
    }
}
