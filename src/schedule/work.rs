use std::collections::VecDeque;
use std::iter::{self, Sum};
use std::ops::ControlFlow;

use crate::mutants::id::MutantId;
use crate::schedule::plan::{PlannedRun, RunPurpose, SelectedTests};
use crate::suite::file::{TestFileId, TestName};
use crate::verdict::{CoveringSelection, EvidenceStore, Outcome};
use crate::workers::process::WorkerExit;
use crate::workers::protocol::{EvidenceOutcome, RunLimit};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunEnd {
    Outcome(EvidenceOutcome),
    NoAnswer,
    WorkerStopped(WorkerExit),
}

impl RunEnd {
    pub fn is_suspect_failure(&self, run: &PlannedRun) -> bool {
        match self {
            Self::Outcome(EvidenceOutcome::Failed { test, .. }) => {
                run.time_sensitivity.affects_failure_of(test.as_ref())
            }
            Self::Outcome(EvidenceOutcome::OverBudget { limit }) => *limit == RunLimit::WallClock,
            Self::NoAnswer => true,
            Self::Outcome(
                EvidenceOutcome::Passed
                | EvidenceOutcome::MissingTests { .. }
                | EvidenceOutcome::Unsupported { .. },
            )
            | Self::WorkerStopped(_) => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Detection {
    Failure {
        test: Option<TestName>,
        message: String,
    },
    OverBudget(RunLimit),
    NoAnswer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attempt {
    First,
    AfterWorkerStop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SuspectFailures {
    pub seen: u32,
    pub not_repeated: u32,
}

impl Sum for SuspectFailures {
    fn sum<I: Iterator<Item = Self>>(failures: I) -> Self {
        failures.fold(Self::default(), |total, failures| Self {
            seen: total.seen + failures.seen,
            not_repeated: total.not_repeated + failures.not_repeated,
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct OpenMutant {
    mutant: MutantId,
    next: PlannedRun,
    is_confirmation: bool,
    attempt: Attempt,
    later: VecDeque<PlannedRun>,
    evidence: EvidenceStore,
    undecided: Vec<String>,
    suspect_failures: SuspectFailures,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ClosedMutant {
    pub mutant: MutantId,
    pub evidence: EvidenceStore,
    pub detection: Option<Detection>,
    pub undecided: Vec<String>,
    pub suspect_failures: SuspectFailures,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usability {
    Usable,
    Unusable,
}

impl Usability {
    pub fn from_run_with_no_mutant(end: &RunEnd) -> Self {
        match end {
            RunEnd::Outcome(EvidenceOutcome::Passed) => Self::Usable,
            RunEnd::Outcome(_) | RunEnd::NoAnswer | RunEnd::WorkerStopped(_) => Self::Unusable,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SuspectedMutant {
    open: OpenMutant,
    covering: CoveringSelection,
    outcome: Outcome,
    detection: Detection,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MutantWork {
    Open(OpenMutant),
    Interrupted(OpenMutant),
    Suspected(SuspectedMutant),
    Closed(ClosedMutant),
}

enum Finding {
    Passed,
    Detected(Outcome, Detection),
    Undecided(String),
}

impl OpenMutant {
    pub fn new(mutant: MutantId, mut runs: VecDeque<PlannedRun>) -> Option<Self> {
        Some(Self {
            mutant,
            next: runs.pop_front()?,
            is_confirmation: false,
            attempt: Attempt::First,
            later: runs,
            evidence: EvidenceStore::default(),
            undecided: vec![],
            suspect_failures: SuspectFailures::default(),
        })
    }

    pub fn next_run(&self) -> &PlannedRun {
        &self.next
    }

    pub fn purpose(&self) -> RunPurpose {
        if self.is_confirmation {
            RunPurpose::Confirmation
        } else {
            RunPurpose::Evidence
        }
    }

    pub fn is_first_attempt(&self) -> bool {
        self.attempt == Attempt::First
    }

    pub fn whole_run_for_file(&self, file: TestFileId) -> Option<&PlannedRun> {
        if self.next.file == file && self.next.tests == SelectedTests::Whole {
            Some(&self.next)
        } else {
            self.later
                .iter()
                .find(|run| run.file == file && run.tests == SelectedTests::Whole)
        }
    }

    pub fn is_promotable_to_whole(&self) -> bool {
        matches!(self.next.tests, SelectedTests::Covering(_))
            && self
                .later
                .iter()
                .any(|run| run.file == self.next.file && run.tests == SelectedTests::Whole)
    }

    pub fn after_whole_visit(mut self, end: RunEnd) -> MutantWork {
        let file = self.next.file;
        let Some(whole_index) = self
            .later
            .iter()
            .position(|run| run.file == file && run.tests == SelectedTests::Whole)
        else {
            return self.after(end);
        };
        if !matches!(self.next.tests, SelectedTests::Covering(_)) {
            return self.after(end);
        }
        let whole_run = self.later.remove(whole_index).expect("whole_index is valid");
        if !self.is_confirmation && end.is_suspect_failure(&whole_run) {
            self.suspect_failures.seen += 1;
            return MutantWork::Open(Self {
                next: whole_run,
                is_confirmation: true,
                attempt: Attempt::First,
                ..self
            });
        }
        let finding = match (end, self.attempt) {
            (RunEnd::Outcome(outcome), _) => Finding::from(outcome),
            (RunEnd::NoAnswer, _) => Finding::Detected(Outcome::OverBudget, Detection::NoAnswer),
            (RunEnd::WorkerStopped(_), Attempt::First) => {
                self.later.insert(whole_index, whole_run);
                self.attempt = Attempt::AfterWorkerStop;
                return MutantWork::Interrupted(self);
            }
            (RunEnd::WorkerStopped(exit), Attempt::AfterWorkerStop) => Finding::from(exit),
        };
        match finding {
            Finding::Passed => {
                self.suspect_failures.not_repeated += u32::from(self.is_confirmation);
                self.evidence.record(self.next.key(), Outcome::Pass);
                self.evidence.record(whole_run.key(), Outcome::Pass);
            }
            Finding::Undecided(reason) => {
                self.undecided.push(reason);
            }
            Finding::Detected(outcome, detection) => {
                self.evidence.record(whole_run.key(), outcome);
                return MutantWork::Closed(self.close(Some(detection)));
            }
        }
        match self.advance() {
            ControlFlow::Continue(open) => MutantWork::Open(open),
            ControlFlow::Break(closed) => MutantWork::Closed(closed),
        }
    }

    pub fn after(mut self, end: RunEnd) -> MutantWork {
        if !self.is_confirmation && end.is_suspect_failure(&self.next) {
            self.suspect_failures.seen += 1;
            return MutantWork::Open(Self {
                is_confirmation: true,
                attempt: Attempt::First,
                ..self
            });
        }
        let finding = match (end, self.attempt) {
            (RunEnd::Outcome(outcome), _) => Finding::from(outcome),
            (RunEnd::NoAnswer, _) => Finding::Detected(Outcome::OverBudget, Detection::NoAnswer),
            (RunEnd::WorkerStopped(_), Attempt::First) => {
                self.attempt = Attempt::AfterWorkerStop;
                return MutantWork::Interrupted(self);
            }
            (RunEnd::WorkerStopped(exit), Attempt::AfterWorkerStop) => Finding::from(exit),
        };
        match finding {
            Finding::Passed => {
                self.suspect_failures.not_repeated += u32::from(self.is_confirmation);
                self.evidence.record(self.next.key(), Outcome::Pass);
            }
            Finding::Undecided(reason) => self.undecided.push(reason),
            Finding::Detected(outcome, detection) => {
                return match &self.next.tests {
                    SelectedTests::Whole => MutantWork::Closed(self.detected(outcome, detection)),
                    SelectedTests::Covering(tests) => MutantWork::Suspected(SuspectedMutant {
                        covering: CoveringSelection {
                            file: self.next.file,
                            tests: tests.clone(),
                        },
                        open: self,
                        outcome,
                        detection,
                    }),
                };
            }
        }
        match self.advance() {
            ControlFlow::Continue(open) => MutantWork::Open(open),
            ControlFlow::Break(closed) => MutantWork::Closed(closed),
        }
    }

    pub fn runs(&self) -> impl Iterator<Item = &PlannedRun> {
        iter::once(&self.next).chain(&self.later)
    }

    fn detected(mut self, outcome: Outcome, detection: Detection) -> ClosedMutant {
        self.evidence.record(self.next.key(), outcome);
        self.close(Some(detection))
    }

    fn advance(mut self) -> ControlFlow<ClosedMutant, Self> {
        match self.later.pop_front() {
            Some(next) => ControlFlow::Continue(Self {
                next,
                is_confirmation: false,
                attempt: Attempt::First,
                ..self
            }),
            None => ControlFlow::Break(self.close(None)),
        }
    }

    fn close(self, detection: Option<Detection>) -> ClosedMutant {
        ClosedMutant {
            mutant: self.mutant,
            evidence: self.evidence,
            detection,
            undecided: self.undecided,
            suspect_failures: self.suspect_failures,
        }
    }
}

impl SuspectedMutant {
    pub fn covering(&self) -> &CoveringSelection {
        &self.covering
    }

    pub fn run(&self) -> &PlannedRun {
        &self.open.next
    }

    pub fn judge(self, covering: Usability) -> ControlFlow<ClosedMutant, OpenMutant> {
        match covering {
            Usability::Usable => {
                ControlFlow::Break(self.open.detected(self.outcome, self.detection))
            }
            Usability::Unusable => self.open.advance(),
        }
    }
}

impl From<EvidenceOutcome> for Finding {
    fn from(outcome: EvidenceOutcome) -> Self {
        match outcome {
            EvidenceOutcome::Passed => Self::Passed,
            EvidenceOutcome::Failed { test, message } => {
                Self::Detected(Outcome::Fail, Detection::Failure { test, message })
            }
            EvidenceOutcome::OverBudget { limit } => {
                Self::Detected(Outcome::OverBudget, Detection::OverBudget(limit))
            }
            EvidenceOutcome::MissingTests { tests } => Self::Undecided(format!(
                "the file did not collect {} of its tests",
                tests.len()
            )),
            EvidenceOutcome::Unsupported { reason } => {
                Self::Undecided(format!("unsupported: {reason}"))
            }
        }
    }
}

impl From<WorkerExit> for Finding {
    fn from(exit: WorkerExit) -> Self {
        match exit {
            WorkerExit::Crashed => Self::Detected(
                Outcome::Fail,
                Detection::Failure {
                    test: None,
                    message: "the mutant ended the worker process two times".into(),
                },
            ),
            WorkerExit::Refused { errors } => {
                Self::Undecided(format!("the worker stopped: {errors}"))
            }
        }
    }
}
