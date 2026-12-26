use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};
use std::mem;
use std::ops::ControlFlow;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::baseline::cost::{ProcessorUse, milliseconds};
use crate::baseline::file::MeasuredFile;
use crate::baseline::relevance::RelevanceOfStockFiles;
use crate::baseline::routes::StockFiles;
use crate::cache::outcomes::RunOutcomes;
use crate::mutants::id::MutantId;
use crate::schedule::plan::{PlannedRun, RunPurpose, plan_runs};
use crate::schedule::trace::{RunTrace, TracedRun};
use crate::schedule::work::{
    ClosedMutant, MutantWork, OpenMutant, RunEnd, SuspectedMutant, Usability,
};
use crate::suite::file::TestFileId;
use crate::verdict::{Coverage, CoveringSelection};
use crate::workers::error::WorkerError;
use crate::workers::pool::{Exchange, Progress, WorkItems, Worker, WorkerPool};
use crate::workers::protocol::EvidenceRun;
use crate::workers::run_loop::RunLoop;

pub const START_OF_STOCK_LANE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, Default)]
pub struct RunTotals {
    pub runs: u32,
    pub reused: u32,
    pub load: Duration,
    pub tests: Duration,
    pub worker: Duration,
}

pub struct FinishedMutants {
    pub mutants: Vec<ClosedMutant>,
    pub selections: BTreeMap<CoveringSelection, Usability>,
    pub totals: RunTotals,
    pub trace: RunTrace,
    pub outcomes: RunOutcomes,
}

#[derive(Default)]
struct RunLog {
    totals: RunTotals,
    trace: RunTrace,
    outcomes: RunOutcomes,
}

struct MutantPhase<'k> {
    started: Instant,
    known: &'k RunOutcomes,
    log: Mutex<RunLog>,
}

enum StoppedMutant {
    Closed(ClosedMutant),
    Suspected(Box<SuspectedMutant>, Option<Usability>),
}

pub fn run_mutants(
    pool: &mut WorkerPool,
    coverage: &BTreeMap<MutantId, Coverage>,
    measured: &BTreeMap<TestFileId, MeasuredFile>,
    stock: &StockFiles,
    relevance: &RelevanceOfStockFiles,
    known: &RunOutcomes,
) -> Result<FinishedMutants, WorkerError> {
    let mut open: Vec<_> = coverage
        .iter()
        .filter_map(|(&mutant, coverage)| match coverage {
            Coverage::Needed(needed) => OpenMutant::new(
                mutant,
                plan_runs(mutant, needed, measured, stock, relevance),
            ),
            Coverage::NotReached | Coverage::NeverDiffers => None,
        })
        .collect();
    let mut mutants = vec![];
    let mut selections = BTreeMap::new();
    let claimed_checks = Mutex::new(BTreeSet::new());
    let phase = MutantPhase {
        started: Instant::now(),
        known,
        log: Mutex::new(RunLog::default()),
    };
    while !open.is_empty() {
        let work = work_items(mem::take(&mut open), measured, pool.sleeping_workers());
        let stopped = pool.run_all(work, |worker, mut open| {
            loop {
                let is_first_attempt = open.is_first_attempt();
                let end = phase.run(worker, open.next_run(), open.purpose(), is_first_attempt)?;
                match open.after(end) {
                    MutantWork::Open(next) => open = next,
                    MutantWork::Interrupted(open) => return Ok(Progress::Interrupted(open)),
                    MutantWork::Closed(closed) => {
                        return Ok(Progress::Finished(StoppedMutant::Closed(closed)));
                    }
                    MutantWork::Suspected(suspect) => {
                        let is_first = claimed_checks
                            .lock()
                            .expect("a worker thread does not panic")
                            .insert(suspect.covering().clone());
                        let check = if is_first {
                            let check = RunPurpose::SelectionCheck;
                            let end = phase.run(worker, suspect.run(), check, true)?;
                            Some(Usability::from_run_with_no_mutant(&end))
                        } else {
                            None
                        };
                        return Ok(Progress::Finished(StoppedMutant::Suspected(
                            Box::new(suspect),
                            check,
                        )));
                    }
                }
            }
        })?;
        let mut suspects = vec![];
        for mutant in stopped {
            match mutant {
                StoppedMutant::Closed(closed) => mutants.push(closed),
                StoppedMutant::Suspected(suspect, check) => {
                    if let Some(usability) = check {
                        selections.insert(suspect.covering().clone(), usability);
                    }
                    suspects.push(suspect);
                }
            }
        }
        for suspect in suspects {
            let usability = selections[suspect.covering()];
            match suspect.judge(usability) {
                ControlFlow::Continue(next) => open.push(next),
                ControlFlow::Break(closed) => mutants.push(closed),
            }
        }
    }
    let RunLog {
        totals,
        trace,
        outcomes,
    } = phase
        .log
        .into_inner()
        .expect("a worker thread does not panic");
    Ok(FinishedMutants {
        mutants,
        selections,
        totals,
        trace,
        outcomes,
    })
}

pub fn work_items(
    mutants: Vec<OpenMutant>,
    measured: &BTreeMap<TestFileId, MeasuredFile>,
    sleeping_workers: u32,
) -> WorkItems<OpenMutant> {
    let expected = |open: &OpenMutant| -> ProcessorUse {
        open.runs()
            .map(|run| measured[&run.file].processor_use())
            .sum()
    };
    let (mut sleeping, mut busy): (Vec<_>, Vec<_>) = mutants
        .into_iter()
        .map(|open| (expected(&open), open))
        .partition(|(expected, _)| expected.is_mostly_idle());
    let needs_stock =
        |(_, open): &(_, OpenMutant)| open.runs().any(|run| run.run_loop == RunLoop::Stock);
    let sleep_in_stock: Duration = sleeping
        .iter()
        .filter(|mutant| needs_stock(mutant))
        .map(|(expected, _)| expected.idle)
        .sum();
    sleeping.sort_by_key(|&(expected, _)| Reverse(expected.idle));
    if sleep_in_stock < START_OF_STOCK_LANE * sleeping_workers {
        let longest_first: Vec<_> = sleeping
            .extract_if(.., |mutant| needs_stock(mutant))
            .collect();
        busy.splice(0..0, longest_first);
    }
    let without_cost = |(_, open)| open;
    WorkItems {
        busy: busy.into_iter().map(without_cost).collect(),
        sleeping: sleeping.into_iter().map(without_cost).collect(),
    }
}

impl MutantPhase<'_> {
    fn log(&self) -> MutexGuard<'_, RunLog> {
        self.log.lock().expect("a worker thread does not panic")
    }

    fn run(
        &self,
        worker: &mut Worker,
        run: &PlannedRun,
        purpose: RunPurpose,
        is_first_attempt: bool,
    ) -> Result<RunEnd, WorkerError> {
        let active = run.active_mutant(purpose);
        if let Some(outcome) = self.known.find(run.file, active, &run.tests) {
            self.log().totals.reused += 1;
            return Ok(RunEnd::Outcome(outcome.clone()));
        }
        let wall_clock = run.budget.wall_clock.as_millis();
        let request = EvidenceRun {
            file: run.file,
            mutant: active.map(|mutant| mutant.0),
            selection: run.tests.for_worker(),
            known_failing: &run.known_failing,
            step_budget: &run.budget.steps,
            timer_budget: &run.budget.timers,
            wall_clock_limit_ms: wall_clock.try_into().unwrap_or(u64::MAX),
        };
        let start_time_before = worker.start_time();
        let started = Instant::now();
        let exchange = worker.evidence(run.run_loop, request, run.budget.wall_clock)?;
        let elapsed = started.elapsed();
        let RunLog {
            totals,
            trace,
            outcomes,
        } = &mut *self.log();
        trace.push(TracedRun::new(
            run,
            purpose,
            worker.number(),
            started - self.started,
            elapsed,
            worker.start_time() - start_time_before,
            &exchange,
        ));
        totals.runs += 1;
        totals.worker += elapsed;
        Ok(match exchange {
            Exchange::Replied(reply) => {
                totals.load += milliseconds(reply.load_ms);
                totals.tests += milliseconds(reply.wall_ms - reply.load_ms);
                let end = RunEnd::Outcome(reply.outcome.clone());
                let is_confirmation = purpose == RunPurpose::Confirmation;
                if is_first_attempt && !is_confirmation && !end.is_suspect_failure(run) {
                    outcomes.record(run.file, active, &run.tests, &reply.outcome);
                }
                end
            }
            Exchange::Silent => RunEnd::NoAnswer,
            Exchange::Stopped(exit) => RunEnd::WorkerStopped(exit),
        })
    }
}
