use std::io::{self, Write};
use std::num::NonZeroU32;
use std::time::Duration;

use serde::Serialize;

use crate::schedule::plan::{PlannedRun, RunPurpose};
use crate::suite::file::TestFileId;
use crate::verdict::Selection;
use crate::workers::pool::Exchange;
use crate::workers::protocol::{EvidenceOutcome, EvidenceReply, ProcessState, RunLimit};

#[derive(Default)]
pub struct RunTrace(Vec<TracedRun>);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TracedRun {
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
    pub fn push(&mut self, run: TracedRun) {
        self.0.push(run);
    }

    pub fn write_to(&self, mut out: impl Write) -> io::Result<()> {
        for run in &self.0 {
            serde_json::to_writer(&mut out, run)?;
            writeln!(out)?;
        }
        out.flush()
    }
}

impl TracedRun {
    pub fn new(
        run: &PlannedRun,
        purpose: RunPurpose,
        worker: usize,
        started: Duration,
        elapsed: Duration,
        worker_start: Duration,
        exchange: &Exchange<EvidenceReply>,
    ) -> Self {
        let milliseconds = |time: Duration| time.as_secs_f64() * 1000.0;
        Self {
            mutant: run.active_mutant(purpose).map(|mutant| mutant.0),
            file: run.file,
            selection: run.tests.selection(),
            is_confirmation: purpose == RunPurpose::Confirmation,
            worker,
            started_ms: milliseconds(started),
            elapsed_ms: milliseconds(elapsed),
            worker_start_ms: milliseconds(worker_start),
            limit_ms: milliseconds(run.budget.wall_clock),
            step_budget: run.budget.steps.total(),
            end: TracedEnd::from(exchange),
        }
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
