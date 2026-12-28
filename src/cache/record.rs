use std::collections::BTreeMap;
use std::num::NonZeroU32;

use serde::{Deserialize, Serialize};

use crate::baseline::file::{Baseline, MeasuredFile};
use crate::baseline::run::{CompletedRun, ExclusionReason};
use crate::cache::closure_numbers::ClosureNumbers;
use crate::cache::outcomes::FileOutcomes;
use crate::mutants::id::MutantId;
use crate::suite::file::{TestFileId, TestName};
use crate::workers::protocol::{EvidenceOutcome, ObservedInputs};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecordedBaseline {
    Repeatable(Box<CompletedRun>),
    Unsupported(String),
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileRecord {
    pub observed: ObservedInputs,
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
            (Some(MeasuredFile::Repeatable(run)), None)
                if run.known_failures.is_empty() && run.unrepeatable_tests.is_empty() =>
            {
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
            observed: outcomes.observed,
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
            observed: self.observed,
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::baseline::tests::{passed, run_of};

    #[test]
    fn a_file_with_an_unrepeatable_test_has_no_record() {
        let nothing = json!({
            "reached": [], "differing": [], "steps": 0, "evaluations": 0, "timers": 0,
            "isTimeSensitive": false,
        });
        let run = |random: &[u32]| {
            let tests = [
                passed("random", random, random),
                passed("steady", &[1], &[1]),
            ];
            run_of(&tests, &nothing)
        };
        let is_recorded = |second: &CompletedRun| {
            let file = TestFileId(0);
            let measured = MeasuredFile::from_two_runs(run(&[1]), second).unwrap();
            let baseline = Baseline {
                measured: BTreeMap::from([(file, measured)]),
                ..Baseline::default()
            };
            RecordedBaseline::of(file, &baseline).is_some()
        };
        assert!(is_recorded(&run(&[1])));
        assert!(!is_recorded(&run(&[2])));
    }
}
