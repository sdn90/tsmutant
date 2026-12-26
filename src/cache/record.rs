use std::collections::BTreeMap;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::baseline::file::{Baseline, MeasuredFile};
use crate::baseline::run::{CompletedRun, ExclusionReason};
use crate::cache::closure_numbers::ClosureNumbers;
use crate::cache::outcomes::FileOutcomes;
use crate::mutants::id::MutantId;
use crate::suite::file::{TestFileId, TestName};
use crate::workers::protocol::EvidenceOutcome;

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecordedBaseline {
    Repeatable(Box<CompletedRun>),
    Unsupported(String),
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRecord {
    baseline: RecordedBaseline,
    covering: Vec<(NonZeroU32, EvidenceOutcome)>,
    whole: Vec<(NonZeroU32, EvidenceOutcome)>,
    checks: Vec<(Vec<TestName>, EvidenceOutcome)>,
}

impl RecordedBaseline {
    pub fn of(file: TestFileId, baseline: &Baseline) -> Option<Self> {
        if baseline.interrupted.contains(&file) {
            return None;
        }
        match (baseline.measured.get(&file), baseline.excluded.get(&file)) {
            (Some(MeasuredFile::Repeatable(run)), None) if run.known_failures.is_empty() => {
                Some(Self::Repeatable(Box::new(run.clone())))
            }
            (None, Some(ExclusionReason::Unsupported(reason))) => {
                Some(Self::Unsupported(reason.clone()))
            }
            _ => None,
        }
    }

    pub fn add_to(self, baseline: &mut Baseline, file: TestFileId) {
        match self {
            Self::Repeatable(run) => {
                let measured = MeasuredFile::Repeatable(*run);
                baseline.measured.insert(file, measured);
            }
            Self::Unsupported(reason) => {
                let reason = ExclusionReason::Unsupported(reason);
                baseline.excluded.insert(file, reason);
            }
        }
    }

    fn renumbered(self, number: impl Fn(MutantId) -> Option<MutantId>) -> Option<Self> {
        match self {
            Self::Repeatable(run) => {
                let run = run.renumbered(number)?;
                Some(Self::Repeatable(Box::new(run)))
            }
            Self::Unsupported(reason) => Some(Self::Unsupported(reason)),
        }
    }
}

impl FileRecord {
    pub fn new(
        baseline: RecordedBaseline,
        outcomes: FileOutcomes,
        numbers: &ClosureNumbers,
    ) -> Option<Self> {
        Some(Self {
            baseline: baseline.renumbered(|mutant| numbers.in_closure(mutant))?,
            covering: numbered_in_closure(outcomes.covering, numbers)?,
            whole: numbered_in_closure(outcomes.whole, numbers)?,
            checks: outcomes.checks.into_iter().collect(),
        })
    }

    pub fn into_results(
        self,
        numbers: &ClosureNumbers,
    ) -> Option<(RecordedBaseline, FileOutcomes)> {
        let outcomes = FileOutcomes {
            covering: numbered_in_project(self.covering, numbers)?,
            whole: numbered_in_project(self.whole, numbers)?,
            checks: BTreeMap::from_iter(self.checks),
        };
        let baseline = self
            .baseline
            .renumbered(|mutant| numbers.in_project(mutant))?;
        Some((baseline, outcomes))
    }
}

fn numbered_in_closure(
    outcomes: BTreeMap<MutantId, EvidenceOutcome>,
    numbers: &ClosureNumbers,
) -> Option<Vec<(NonZeroU32, EvidenceOutcome)>> {
    outcomes
        .into_iter()
        .map(|(mutant, outcome)| Some((numbers.in_closure(mutant)?.0, outcome)))
        .collect()
}

fn numbered_in_project(
    outcomes: Vec<(NonZeroU32, EvidenceOutcome)>,
    numbers: &ClosureNumbers,
) -> Option<BTreeMap<MutantId, EvidenceOutcome>> {
    outcomes
        .into_iter()
        .map(|(number, outcome)| Some((numbers.in_project(MutantId(number))?, outcome)))
        .collect()
}
