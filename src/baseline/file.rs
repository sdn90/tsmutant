use std::collections::{BTreeMap, BTreeSet};

use crate::baseline::cost::{ProcessorUse, RunCost, RunCounts};
use crate::baseline::routes::files_with_known_failures;
use crate::baseline::run::{CompletedRun, ExclusionReason, KnownFailures};
use crate::baseline::time_sensitivity::TimeSensitivity;
use crate::mutants::id::MutantId;
use crate::suite::file::{TestFileId, TestName};
use crate::workers::protocol::ObservedInputs;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MeasuredFile {
    Repeatable(CompletedRun),
    Unrepeatable {
        tests: Vec<TestName>,
        known_failures: KnownFailures,
        cost: RunCost,
        processor_use: ProcessorUse,
        time_sensitivity: TimeSensitivity,
    },
}

impl MeasuredFile {
    pub fn from_two_runs(
        first: CompletedRun,
        second: &CompletedRun,
    ) -> Result<Self, ExclusionReason> {
        let unrepeatable_failure = first
            .failure_missing_in(second)
            .or_else(|| second.failure_missing_in(&first));
        if let Some(reason) = unrepeatable_failure {
            return Err(reason);
        }
        if first.has_same_structure_as(second) {
            let unrepeatable_tests = first.unrepeatable_tests_against(second);
            if first.tests.is_empty() || unrepeatable_tests.len() < first.tests.len() {
                let mut widened = first.widened_to(second);
                widened.unrepeatable_tests = unrepeatable_tests;
                return Ok(Self::Repeatable(widened));
            }
        }
        Ok(Self::Unrepeatable {
            cost: first.cost().largest(second.cost()),
            processor_use: first.processor_use,
            time_sensitivity: first.time_sensitivity().join(second.time_sensitivity()),
            tests: first.tests.into_keys().collect(),
            known_failures: first.known_failures,
        })
    }

    pub fn is_fully_repeatable(&self) -> bool {
        matches!(self, Self::Repeatable(run) if run.unrepeatable_tests.is_empty())
    }

    pub fn known_failures(&self) -> &KnownFailures {
        match self {
            Self::Repeatable(run) => &run.known_failures,
            Self::Unrepeatable { known_failures, .. } => known_failures,
        }
    }

    pub fn time_sensitivity(&self) -> TimeSensitivity {
        match self {
            Self::Repeatable(run) => run.time_sensitivity(),
            Self::Unrepeatable {
                time_sensitivity, ..
            } => time_sensitivity.clone(),
        }
    }

    pub fn reached_mutants(&self) -> usize {
        match self {
            Self::Repeatable(run) => run.reached_mutants,
            Self::Unrepeatable { .. } => usize::MAX,
        }
    }

    pub fn processor_use(&self) -> ProcessorUse {
        match self {
            Self::Repeatable(run) => run.processor_use,
            Self::Unrepeatable { processor_use, .. } => *processor_use,
        }
    }

    pub fn cost(&self) -> RunCost {
        match self {
            Self::Repeatable(run) => run.cost(),
            Self::Unrepeatable { cost, .. } => *cost,
        }
    }

    pub fn cost_of(&self, tests: &[TestName]) -> RunCost {
        match self {
            Self::Repeatable(run) => run.cost_of(tests),
            Self::Unrepeatable { cost, .. } => *cost,
        }
    }

    pub fn counts(&self) -> RunCounts {
        match self {
            Self::Repeatable(run) => run.counts_of(run.tests.keys()),
            Self::Unrepeatable { cost, .. } => RunCounts::outside_tests(*cost),
        }
    }

    pub fn counts_of(&self, tests: &[TestName]) -> RunCounts {
        match self {
            Self::Repeatable(run) => run.counts_of(tests),
            Self::Unrepeatable { cost, .. } => RunCounts::outside_tests(*cost),
        }
    }

    pub fn tests(&self) -> Vec<&TestName> {
        match self {
            Self::Repeatable(run) => run.tests.keys().collect(),
            Self::Unrepeatable { tests, .. } => tests.iter().collect(),
        }
    }

    pub fn can_batch_mutant(&self, mutant: MutantId) -> bool {
        match self {
            Self::Repeatable(run) => {
                run.known_failures.is_empty()
                    && run.unrepeatable_tests.is_empty()
                    && !run.has_concurrent_groups()
                    && !run.outside_tests.reached.contains(&mutant.0)
            }
            Self::Unrepeatable { .. } => false,
        }
    }

    pub fn can_visit_mutant(&self, mutant: MutantId) -> bool {
        match self {
            Self::Repeatable(run) => !run.outside_tests.differing.contains(&mutant.0),
            Self::Unrepeatable { .. } => false,
        }
    }

    pub fn visit_start_before(&self, mutant: MutantId) -> Option<&TestName> {
        match self {
            Self::Repeatable(run) => run.first_test_reaching(mutant),
            Self::Unrepeatable { .. } => None,
        }
    }

    pub fn visit_sort_key(&self, mutant: MutantId) -> usize {
        match self {
            Self::Repeatable(run) => run
                .first_test_reaching(mutant)
                .and_then(|test| run.test_order_index(test))
                .map_or(0, |index| index + 1),
            Self::Unrepeatable { .. } => 0,
        }
    }
}

#[derive(Debug, Default)]
pub struct Baseline {
    pub measured: BTreeMap<TestFileId, MeasuredFile>,
    pub excluded: BTreeMap<TestFileId, ExclusionReason>,
    pub interrupted: BTreeSet<TestFileId>,
    pub observed: BTreeMap<TestFileId, ObservedInputs>,
}

impl Baseline {
    pub fn joined_with(mut self, other: Self) -> Self {
        self.measured.extend(other.measured);
        self.excluded.extend(other.excluded);
        self.interrupted.extend(other.interrupted);
        self.observed.extend(other.observed);
        self
    }

    pub fn files_with_known_failures(&self) -> impl Iterator<Item = (TestFileId, &KnownFailures)> {
        files_with_known_failures(&self.measured)
    }

    pub fn incomplete_files(&self) -> impl Iterator<Item = TestFileId> {
        let kept = self.files_with_known_failures().map(|(file, _)| file);
        self.excluded.keys().copied().chain(kept)
    }

    pub fn has(&self, file: TestFileId) -> bool {
        self.measured.contains_key(&file) || self.excluded.contains_key(&file)
    }

    pub fn take_files(&mut self, is_taken: impl Fn(TestFileId) -> bool) -> Self {
        let is_taken = |file: &TestFileId| is_taken(*file);
        Self {
            measured: self
                .measured
                .extract_if(.., |file, _| is_taken(file))
                .collect(),
            excluded: self
                .excluded
                .extract_if(.., |file, _| is_taken(file))
                .collect(),
            interrupted: self.interrupted.extract_if(.., is_taken).collect(),
            observed: self
                .observed
                .extract_if(.., |file, _| is_taken(file))
                .collect(),
        }
    }
}
