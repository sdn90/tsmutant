use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::num::NonZeroU32;
use std::path::Path;
use std::time::Duration;

use serde::Serialize;

use crate::schedule::plan::{PlannedRun, RunPurpose};
use crate::suite::file::TestFileId;
use crate::verdict::Selection;
use crate::workers::pool::Exchange;
use crate::workers::protocol::{
    BatchMutantResult, EvidenceBatchReply, EvidenceOutcome, EvidenceReply, ProcessState, RunLimit,
    VisitReply, VisitTrialOutcome, VisitTrialReply,
};

#[derive(Default)]
pub struct RunTrace {
    runs: Vec<TracedRun>,
    sink: Option<TraceSink>,
}

struct TraceSink {
    out: BufWriter<File>,
    error: Option<io::Error>,
}

impl TraceSink {
    fn write(&mut self, run: &TracedRun) {
        if self.error.is_some() {
            return;
        }
        let result = (|| {
            serde_json::to_writer(&mut self.out, run)?;
            writeln!(self.out)?;
            self.out.flush()
        })();
        if let Err(error) = result {
            self.error = Some(error);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TraceTiming {
    pub worker: usize,
    pub started: Duration,
    pub elapsed: Duration,
    pub worker_start: Duration,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum RunMode {
    Single,
    Batch,
    Visit,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TracedRun {
    mode: RunMode,
    mutant: Option<NonZeroU32>,
    file: TestFileId,
    selection: Selection,
    is_confirmation: bool,
    worker: usize,
    started_ms: f64,
    elapsed_ms: f64,
    worker_start_ms: f64,
    limit_ms: f64,
    step_budget: u64,
    #[serde(flatten)]
    end: TracedEnd,
}

#[derive(Debug, Serialize)]
#[serde(
    tag = "end",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
enum TracedEnd {
    Replied {
        outcome: &'static str,
        is_dirty: bool,
        steps: u64,
        timers: u64,
        load_ms: f64,
        wall_ms: f64,
        cpu_ms: f64,
        idle_ms: f64,
    },
    Silent,
    WorkerStopped,
}

impl RunTrace {
    pub fn create(path: &Path) -> io::Result<Self> {
        let file = File::create(path)?;
        Ok(Self {
            runs: Vec::new(),
            sink: Some(TraceSink {
                out: BufWriter::new(file),
                error: None,
            }),
        })
    }

    pub fn push(&mut self, run: TracedRun) {
        match &mut self.sink {
            Some(sink) => sink.write(&run),
            None => self.runs.push(run),
        }
    }

    pub fn take_error(&mut self) -> Option<io::Error> {
        self.sink.as_mut().and_then(|sink| sink.error.take())
    }

    #[allow(dead_code)]
    pub fn write_to(&self, mut out: impl Write) -> io::Result<()> {
        for run in &self.runs {
            serde_json::to_writer(&mut out, run)?;
            writeln!(out)?;
        }
        out.flush()
    }
}

fn duration_ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

impl TracedRun {
    fn build(
        mode: RunMode,
        run: &PlannedRun,
        purpose: RunPurpose,
        timing: TraceTiming,
        end: TracedEnd,
    ) -> Self {
        Self {
            mode,
            mutant: run.active_mutant(purpose).map(|mutant| mutant.0),
            file: run.file,
            selection: run.tests.selection(),
            is_confirmation: purpose == RunPurpose::Confirmation,
            worker: timing.worker,
            started_ms: duration_ms(timing.started),
            elapsed_ms: duration_ms(timing.elapsed),
            worker_start_ms: duration_ms(timing.worker_start),
            limit_ms: duration_ms(run.budget.wall_clock),
            step_budget: run.budget.steps.total(),
            end,
        }
    }

    pub fn new(
        run: &PlannedRun,
        purpose: RunPurpose,
        timing: TraceTiming,
        exchange: &Exchange<EvidenceReply>,
    ) -> Self {
        Self::build(
            RunMode::Single,
            run,
            purpose,
            timing,
            TracedEnd::from(exchange),
        )
    }

    pub fn from_batch(
        run: &PlannedRun,
        purpose: RunPurpose,
        timing: TraceTiming,
        exchange: &Exchange<EvidenceBatchReply>,
        result: Option<&BatchMutantResult>,
    ) -> Self {
        let end = match exchange {
            Exchange::Replied(reply) => TracedEnd::Replied {
                outcome: result
                    .and_then(|item| item.outcome.as_ref())
                    .map_or("missing-result", outcome_name),
                is_dirty: reply.process == ProcessState::Dirty,
                steps: result.map_or(0, |item| item.steps),
                timers: 0,
                load_ms: reply.load_ms,
                wall_ms: reply.wall_ms,
                cpu_ms: reply.cpu_ms,
                idle_ms: reply.idle_ms,
            },
            Exchange::Silent => TracedEnd::Silent,
            Exchange::Stopped(_) => TracedEnd::WorkerStopped,
        };
        Self::build(RunMode::Batch, run, purpose, timing, end)
    }

    pub fn from_visit(
        run: &PlannedRun,
        purpose: RunPurpose,
        timing: TraceTiming,
        exchange: &Exchange<VisitReply>,
        trial: Option<&VisitTrialReply>,
    ) -> Self {
        let timing = match trial {
            Some(item)
                if matches!(item.outcome, VisitTrialOutcome::Evidence(_))
                    && item.wall_ms.is_finite()
                    && item.wall_ms >= 0.0 =>
            {
                TraceTiming {
                    elapsed: Duration::from_secs_f64(item.wall_ms / 1000.0),
                    ..timing
                }
            }
            _ => timing,
        };
        let end = match exchange {
            Exchange::Replied(reply) => {
                let outcome = match trial.map(|item| &item.outcome) {
                    Some(VisitTrialOutcome::Evidence(outcome)) => outcome_name(outcome),
                    Some(VisitTrialOutcome::NeedsSeparateLoad { .. }) => "needs-separate-load",
                    None => "missing-result",
                };
                TracedEnd::Replied {
                    outcome,
                    is_dirty: reply.process == ProcessState::Dirty,
                    steps: trial.map_or(0, |item| item.steps),
                    timers: 0,
                    load_ms: reply.load_ms,
                    wall_ms: trial.map_or(reply.wall_ms, |item| item.wall_ms),
                    cpu_ms: reply.cpu_ms,
                    idle_ms: reply.idle_ms,
                }
            }
            Exchange::Silent => TracedEnd::Silent,
            Exchange::Stopped(_) => TracedEnd::WorkerStopped,
        };
        Self::build(RunMode::Visit, run, purpose, timing, end)
    }
}

impl From<&Exchange<EvidenceReply>> for TracedEnd {
    fn from(exchange: &Exchange<EvidenceReply>) -> Self {
        match exchange {
            Exchange::Replied(reply) => Self::Replied {
                outcome: outcome_name(&reply.outcome),
                is_dirty: reply.process == ProcessState::Dirty,
                steps: reply.steps,
                timers: reply.timers,
                load_ms: reply.load_ms,
                wall_ms: reply.wall_ms,
                cpu_ms: reply.cpu_ms,
                idle_ms: reply.idle_ms,
            },
            Exchange::Silent => Self::Silent,
            Exchange::Stopped(_) => Self::WorkerStopped,
        }
    }
}

fn outcome_name(outcome: &EvidenceOutcome) -> &'static str {
    match outcome {
        EvidenceOutcome::Passed => "passed",
        EvidenceOutcome::Failed { .. } => "failed",
        EvidenceOutcome::OverBudget {
            limit: RunLimit::Steps,
        } => "over-steps",
        EvidenceOutcome::OverBudget {
            limit: RunLimit::Timers,
        } => "over-timers",
        EvidenceOutcome::OverBudget {
            limit: RunLimit::WallClock,
        } => "over-wall-clock",
        EvidenceOutcome::OverBudget {
            limit: RunLimit::NoProgress,
        } => "no-progress",
        EvidenceOutcome::MissingTests { .. } => "missing-tests",
        EvidenceOutcome::Unsupported { .. } => "unsupported",
    }
}
