use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::baseline::cost::{ProcessorUse, RunCost, RunCounts, milliseconds};
use crate::baseline::time_sensitivity::TimeSensitivity;
use crate::mutants::id::MutantId;
use crate::suite::file::TestName;
use crate::workers::process::WorkerExit;
use crate::workers::protocol::{
    BaselineOutcome, BaselineReply, BaselineTestResult, CompletedBaseline, FailedPart, Reach,
};

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ExclusionReason {
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("the test \"{}\" fails outside its body without a mutant: {message}", test.as_str())]
    FailingOutsideBody { test: TestName, message: String },
    #[error("the test \"{}\" fails in 1 of 2 runs without a mutant: {message}", test.as_str())]
    UnrepeatableFailure { test: TestName, message: String },
    #[error("the file fails without a mutant: {0}")]
    FailingFile(String),
    #[error("the worker gave no answer without a mutant")]
    NoAnswer,
    #[error("the worker stopped without a mutant: {0}")]
    WorkerStopped(String),
}

impl From<WorkerExit> for ExclusionReason {
    fn from(exit: WorkerExit) -> Self {
        Self::WorkerStopped(match exit {
            WorkerExit::Crashed => "a signal ended the process".into(),
            WorkerExit::Refused { errors } => errors,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeasuredTest {
    pub reach: Reach,
    pub wall: Duration,
}

pub type KnownFailures = BTreeMap<TestName, String>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletedRun {
    pub tests: BTreeMap<TestName, MeasuredTest>,
    pub known_failures: KnownFailures,
    pub outside_tests: Reach,
    pub reached_mutants: usize,
    pub processor_use: ProcessorUse,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub unrepeatable_tests: BTreeSet<TestName>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub test_order: Vec<TestName>,
    skipped: BTreeSet<TestName>,
    concurrent_groups: Vec<Vec<TestName>>,
    outside_wall: Duration,
}

impl CompletedRun {
    pub fn from_reply(reply: BaselineReply) -> Result<Self, ExclusionReason> {
        let completed = match reply.outcome {
            BaselineOutcome::Completed(completed) => completed,
            BaselineOutcome::Unsupported { reason } => {
                return Err(ExclusionReason::Unsupported(reason));
            }
        };
        let CompletedBaseline {
            tests: results,
            outside_tests,
            concurrent_groups,
            file_errors,
        } = completed;
        if let Some(error) = file_errors.into_iter().next() {
            return Err(ExclusionReason::FailingFile(error));
        }
        let mut tests = BTreeMap::new();
        let mut known_failures = KnownFailures::new();
        let mut skipped = BTreeSet::new();
        let mut test_order = Vec::new();
        for test in results {
            match test.result {
                BaselineTestResult::Skipped => {
                    skipped.insert(test.id);
                }
                BaselineTestResult::Passed { wall_ms, reach } => {
                    let wall = milliseconds(wall_ms);
                    test_order.push(test.id.clone());
                    tests.insert(test.id, MeasuredTest { reach, wall });
                }
                BaselineTestResult::Failed {
                    failed_in: FailedPart::OutsideBody,
                    message,
                    ..
                } => {
                    return Err(ExclusionReason::FailingOutsideBody {
                        test: test.id,
                        message,
                    });
                }
                BaselineTestResult::Failed {
                    failed_in: FailedPart::Body,
                    message,
                    wall_ms,
                    reach,
                } => {
                    let wall = milliseconds(wall_ms);
                    test_order.push(test.id.clone());
                    known_failures.insert(test.id.clone(), message);
                    tests.insert(test.id, MeasuredTest { reach, wall });
                }
            }
        }
        let inside: Duration = tests.values().map(|test| test.wall).sum();
        let outside_wall = milliseconds(reply.wall_ms)
            .saturating_sub(inside)
            .max(milliseconds(reply.load_ms));
        let reached_mutants = reached_mutants(&tests, &outside_tests).len();
        Ok(Self {
            tests,
            known_failures,
            outside_tests,
            reached_mutants,
            processor_use: ProcessorUse {
                cpu: milliseconds(reply.cpu_ms),
                idle: milliseconds(reply.idle_ms),
            },
            unrepeatable_tests: BTreeSet::new(),
            test_order,
            skipped,
            concurrent_groups,
            outside_wall,
        })
    }

    pub fn has_concurrent_groups(&self) -> bool {
        !self.concurrent_groups.is_empty()
    }

    pub fn reached(&self) -> BTreeSet<NonZeroU32> {
        reached_mutants(&self.tests, &self.outside_tests)
    }

    pub fn cost(&self) -> RunCost {
        self.cost_outside_tests() + self.tests.values().map(MeasuredTest::cost).sum()
    }

    pub fn cost_of(&self, tests: &[TestName]) -> RunCost {
        self.cost_outside_tests() + tests.iter().map(|test| self.tests[test].cost()).sum()
    }

    pub fn counts_of<'t>(&self, tests: impl IntoIterator<Item = &'t TestName>) -> RunCounts {
        let mut counts = RunCounts::outside_tests(self.cost_outside_tests());
        for name in tests {
            let RunCost { steps, timers, .. } = self.tests[name].cost();
            for (by_test, count) in [(&mut counts.steps, steps), (&mut counts.timers, timers)] {
                if count > 0 {
                    by_test.tests.insert(name.clone(), count);
                }
            }
        }
        counts
    }

    fn cost_outside_tests(&self) -> RunCost {
        RunCost::new(&self.outside_tests, self.outside_wall)
    }

    pub fn time_sensitivity(&self) -> TimeSensitivity {
        let mut reaches = self.tests.values().map(|test| &test.reach);
        if !self.outside_tests.is_time_sensitive && !reaches.any(|reach| reach.is_time_sensitive) {
            return TimeSensitivity::Nowhere;
        }
        let steady_tests = self
            .tests
            .iter()
            .filter(|(_, test)| !test.reach.is_time_sensitive)
            .map(|(name, _)| name.clone())
            .collect();
        TimeSensitivity::EverywhereExcept { steady_tests }
    }

    pub fn failure_missing_in(&self, other: &Self) -> Option<ExclusionReason> {
        self.known_failures
            .iter()
            .find(|(test, _)| !other.known_failures.contains_key(*test))
            .map(|(test, message)| ExclusionReason::UnrepeatableFailure {
                test: test.clone(),
                message: message.clone(),
            })
    }

    pub fn has_same_structure_as(&self, other: &Self) -> bool {
        self.outside_tests.is_same_path_as(&other.outside_tests)
            && self.skipped == other.skipped
            && self.concurrent_groups == other.concurrent_groups
            && self.test_order == other.test_order
            && self.tests.keys().eq(other.tests.keys())
    }

    pub fn first_test_reaching(&self, mutant: MutantId) -> Option<&TestName> {
        let id = mutant.0;
        if self.test_order.is_empty()
            || self.has_concurrent_groups()
            || self.outside_tests.reached.contains(&id)
            || self.outside_tests.differing.contains(&id)
            || self.outside_tests.deferred.contains(&id)
        {
            return None;
        }
        self.test_order.iter().find(|name| {
            self.unrepeatable_tests.contains(*name)
                || self.tests.get(*name).is_some_and(|test| {
                    test.reach.reached.contains(&id)
                        || test.reach.differing.contains(&id)
                        || test.reach.deferred.contains(&id)
                })
        })
    }

    pub fn test_order_index(&self, test: &TestName) -> Option<usize> {
        self.test_order.iter().position(|name| name == test)
    }

    pub fn unrepeatable_tests_against(&self, other: &Self) -> BTreeSet<TestName> {
        self.tests
            .iter()
            .filter(|(name, test)| !test.reach.is_same_path_as(&other.tests[*name].reach))
            .map(|(name, _)| name.clone())
            .collect()
    }

    pub fn renumbered(self, number: impl Fn(MutantId) -> Option<MutantId>) -> Option<Self> {
        let tests = self
            .tests
            .into_iter()
            .map(|(name, MeasuredTest { reach, wall })| {
                let reach = reach.renumbered(&number)?;
                Some((name, MeasuredTest { reach, wall }))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            tests,
            outside_tests: self.outside_tests.renumbered(&number)?,
            ..self
        })
    }

    pub fn widened_to(mut self, other: &Self) -> Self {
        self.outside_wall = self.outside_wall.max(other.outside_wall);
        self.outside_tests.widen_to(&other.outside_tests);
        for (name, test) in &mut self.tests {
            if let Some(same) = other.tests.get(name) {
                test.wall = test.wall.max(same.wall);
                test.reach.widen_to(&same.reach);
            }
        }
        self.reached_mutants = self.reached().len();
        self
    }
}

fn reached_mutants(
    tests: &BTreeMap<TestName, MeasuredTest>,
    outside_tests: &Reach,
) -> BTreeSet<NonZeroU32> {
    tests
        .values()
        .map(|test| &test.reach)
        .chain([outside_tests])
        .flat_map(|reach| reach.reached.iter().copied())
        .collect()
}

impl MeasuredTest {
    fn cost(&self) -> RunCost {
        RunCost::new(&self.reach, self.wall)
    }
}
