use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::oracle::batch::run_batch;
use crate::oracle::error::OracleError;
use crate::oracle::interrupt::Interrupt;
use crate::oracle::plan::{MutantPlan, TestBatch};
use crate::oracle::pool::map_in_parallel;
use crate::oracle::report::{Failure, TestRunOutcome};
use crate::oracle::text::MutatedModules;
use crate::oracle::vitest::Vitest;
use crate::oracle::vitest::outcome::FinishedFile;
use crate::oracle::workspace::{ModuleTexts, Workspace};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProjectText {
    Original,
    Reprinted,
}

impl fmt::Display for ProjectText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Original => "unchanged project",
            Self::Reprinted => "project with reprinted modules and no mutant",
        })
    }
}

pub struct NamedTestsBaseline(BTreeMap<TestBatch, TestRunOutcome>);

impl NamedTestsBaseline {
    pub fn outcome_of(&self, batch: &TestBatch) -> TestRunOutcome {
        self.0[batch].clone()
    }
}

pub fn check_baseline(
    workspaces: &mut [Workspace<'_>],
    vitest: &Vitest,
    modules: &MutatedModules,
    plans: &[MutantPlan],
    interrupt: &Interrupt,
) -> Result<NamedTestsBaseline, OracleError> {
    let reprinted: ModuleTexts = plans
        .iter()
        .map(|plan| &plan.mutant.module)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .map(|module| (module.clone(), modules.reprinted_text(module)))
        .collect();
    let checks: Vec<_> = batches_without_overlap(plans)
        .into_iter()
        .flat_map(|batch| {
            [ProjectText::Original, ProjectText::Reprinted].map(|text| (text, batch.clone()))
        })
        .collect();
    let original = ModuleTexts::new();
    let finished = map_in_parallel(
        workspaces,
        &checks,
        interrupt,
        |workspace, (text, batch)| {
            let texts = match text {
                ProjectText::Original => &original,
                ProjectText::Reprinted => &reprinted,
            };
            run_batch(workspace, vitest, texts, batch)
        },
    )?;

    let mut problems = vec![];
    let mut named = BTreeMap::new();
    for ((text, batch), files) in checks.into_iter().zip(finished) {
        for (test_file, result) in &files {
            problems.extend(
                problem_of(&batch, result).map(|problem| format!("{test_file}, {text}: {problem}")),
            );
        }
        if matches!(batch, TestBatch::NamedTests { .. }) && text == ProjectText::Reprinted {
            let outcome = files.into_values().next().map(|result| result.outcome);
            named.insert(batch, outcome.expect("a batch of named tests has one file"));
        }
    }
    if problems.is_empty() {
        Ok(NamedTestsBaseline(named))
    } else {
        Err(OracleError::Baseline(problems))
    }
}

fn batches_without_overlap(plans: &[MutantPlan]) -> BTreeSet<TestBatch> {
    let mut whole_files = BTreeSet::new();
    let mut batches = BTreeSet::new();
    for batch in plans.iter().flat_map(|plan| &plan.batches) {
        match batch {
            TestBatch::WholeFiles(test_files) => whole_files.extend(test_files.iter().cloned()),
            TestBatch::NamedTests { .. } => {
                batches.insert(batch.clone());
            }
        }
    }
    if !whole_files.is_empty() {
        batches.insert(TestBatch::WholeFiles(whole_files));
    }
    batches
}

fn problem_of(batch: &TestBatch, result: &FinishedFile) -> Option<String> {
    let names = match batch {
        TestBatch::WholeFiles(_) => return failure_of(&result.outcome),
        TestBatch::NamedTests { names, .. } => names,
    };
    let missing = missing_names(names, &result.executed);
    (!missing.is_empty() && result.outcome == TestRunOutcome::Pass)
        .then(|| format!("did not run: {}", missing.join(", ")))
}

fn failure_of(outcome: &TestRunOutcome) -> Option<String> {
    match outcome {
        TestRunOutcome::Pass => None,
        TestRunOutcome::NoResult => Some("no result within the limit".into()),
        TestRunOutcome::Fail(Failure::Tests { failed_tests }) => {
            Some(format!("failed tests: {}", failed_tests.join(", ")))
        }
        TestRunOutcome::Fail(
            Failure::FileNotLoaded { message } | Failure::OutsideTests { message },
        ) => Some(message.clone()),
    }
}

pub fn missing_names(names: &BTreeSet<String>, executed: &[String]) -> Vec<String> {
    names
        .iter()
        .filter(|name| !executed.contains(name))
        .cloned()
        .collect()
}
