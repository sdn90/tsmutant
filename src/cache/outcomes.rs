use std::collections::BTreeMap;

use crate::mutants::id::MutantId;
use crate::schedule::plan::SelectedTests;
use crate::suite::file::{TestFileId, TestName};
use crate::workers::protocol::{EvidenceOutcome, ObservedInputs, RunLimit};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileOutcomes {
    pub covering: BTreeMap<MutantId, EvidenceOutcome>,
    pub whole: BTreeMap<MutantId, EvidenceOutcome>,
    pub checks: BTreeMap<Vec<TestName>, EvidenceOutcome>,
    pub observed: ObservedInputs,
}

#[derive(Debug, Default)]
pub struct RunOutcomes(BTreeMap<TestFileId, FileOutcomes>);

impl RunOutcomes {
    pub fn insert_file(&mut self, file: TestFileId, outcomes: FileOutcomes) {
        self.0.insert(file, outcomes);
    }

    pub fn joined_with(mut self, other: Self) -> Self {
        self.0.extend(other.0);
        self
    }

    pub fn of_file(&self, file: TestFileId) -> Option<&FileOutcomes> {
        self.0.get(&file)
    }

    pub fn find(
        &self,
        file: TestFileId,
        mutant: Option<MutantId>,
        tests: &SelectedTests,
    ) -> Option<&EvidenceOutcome> {
        let outcomes = self.0.get(&file)?;
        match (mutant, tests) {
            (Some(mutant), SelectedTests::Whole) => outcomes.whole.get(&mutant),
            (Some(mutant), SelectedTests::Covering(_)) => outcomes.covering.get(&mutant),
            (None, SelectedTests::Covering(tests)) => outcomes.checks.get(tests),
            (None, SelectedTests::Whole) => None,
        }
    }

    pub fn record(
        &mut self,
        file: TestFileId,
        mutant: Option<MutantId>,
        tests: &SelectedTests,
        outcome: &EvidenceOutcome,
        observed: Option<&ObservedInputs>,
    ) {
        let Some(observed) = observed else {
            return;
        };
        if depends_on_machine_load(outcome) {
            return;
        }
        let outcomes = self.0.entry(file).or_default();
        outcomes.observed.merge(observed);
        let outcome = outcome.clone();
        match (mutant, tests) {
            (Some(mutant), SelectedTests::Whole) => {
                outcomes.whole.insert(mutant, outcome);
            }
            (Some(mutant), SelectedTests::Covering(_)) => {
                outcomes.covering.insert(mutant, outcome);
            }
            (None, SelectedTests::Covering(tests)) => {
                outcomes.checks.insert(tests.clone(), outcome);
            }
            (None, SelectedTests::Whole) => {}
        }
    }
}

impl FileOutcomes {
    pub fn joined_with(mut self, newer: &Self) -> Self {
        self.covering.extend(newer.covering.clone());
        self.whole.extend(newer.whole.clone());
        self.checks.extend(newer.checks.clone());
        self.observed.merge(&newer.observed);
        self
    }
}

fn depends_on_machine_load(outcome: &EvidenceOutcome) -> bool {
    matches!(
        outcome,
        EvidenceOutcome::OverBudget {
            limit: RunLimit::WallClock
        }
    )
}
