use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::mem;
use std::ops::ControlFlow;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::baseline::cost::{ProcessorUse, milliseconds};
use crate::baseline::coverage::load_observed_mutants;
use crate::baseline::file::MeasuredFile;
use crate::baseline::relevance::RelevanceOfStockFiles;
use crate::baseline::routes::StockFiles;
use crate::cache::outcomes::RunOutcomes;
use crate::mutants::id::MutantId;
use crate::schedule::plan::{PlannedRun, RunPurpose, plan_runs};
use crate::schedule::trace::{RunTrace, TraceTiming, TracedRun};
use crate::schedule::work::{
    ClosedMutant, MutantWork, OpenMutant, RunEnd, SuspectedMutant, Usability,
};
use crate::suite::file::TestFileId;
use crate::verdict::{Coverage, CoveringSelection};
use crate::workers::error::WorkerError;
use crate::workers::pool::{Exchange, Progress, WorkItems, Worker, WorkerPool};
use crate::workers::protocol::{
    BatchMutant, EvidenceBatchRun, EvidenceRun, VisitRun, VisitTrial, VisitTrialOutcome,
};
use crate::workers::run_loop::RunLoop;

pub const START_OF_STOCK_LANE: Duration = Duration::from_secs(2);
const STOCK_BATCH_SIZE: usize = 32;
const VISIT_BATCH_SIZE: usize = 32;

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
    Requeue(OpenMutant),
    Fallback(OpenMutant),
}

enum WorkUnit {
    Single(Box<OpenMutant>),
    Batch(Vec<OpenMutant>),
}

pub fn run_mutants(
    pool: &mut WorkerPool,
    coverage: &BTreeMap<MutantId, Coverage>,
    measured: &BTreeMap<TestFileId, MeasuredFile>,
    stock: &StockFiles,
    relevance: &RelevanceOfStockFiles,
    known: &RunOutcomes,
    trace: RunTrace,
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
    let mut single_only: Vec<OpenMutant> = vec![];
    let mut mutants = vec![];
    let mut selections = BTreeMap::new();
    let claimed_checks = Mutex::new(BTreeSet::new());
    let unusable_visit_files: Mutex<BTreeSet<TestFileId>> = Mutex::new(BTreeSet::new());
    let phase = MutantPhase {
        started: Instant::now(),
        known,
        log: Mutex::new(RunLog {
            trace,
            ..RunLog::default()
        }),
    };
    let load_observed = load_observed_mutants(measured);
    let mut by_stock_file: BTreeMap<TestFileId, Vec<OpenMutant>> = BTreeMap::new();
    let mut rest = vec![];
    for item in open {
        let next = item.next_run();
        let can_visit = next.run_loop == RunLoop::Stock
            && !load_observed.contains_key(&next.mutant)
            && known.find(next.file, Some(next.mutant), &next.tests).is_none();
        if can_visit {
            by_stock_file.entry(next.file).or_default().push(item);
        } else {
            rest.push(item);
        }
    }
    let mut visit_batches: VecDeque<(TestFileId, Vec<OpenMutant>)> = VecDeque::new();
    for (file, mut group) in by_stock_file {
        if group.len() < 2 {
            rest.extend(group);
            continue;
        }
        while !group.is_empty() {
            let take = group.len().min(VISIT_BATCH_SIZE);
            let batch: Vec<_> = group.drain(..take).collect();
            if batch.len() >= 2 {
                visit_batches.push_back((file, batch));
            } else {
                rest.extend(batch);
            }
        }
    }
    open = rest;
    if !visit_batches.is_empty() {
        let visit_work = WorkItems {
            busy: visit_batches,
            sleeping: VecDeque::new(),
        };
        let batch_results = pool.run_all(visit_work, |worker, (file, batch)| {
            if unusable_visit_files
                .lock()
                .expect("a worker thread does not panic")
                .contains(&file)
            {
                return Ok(Progress::Finished((vec![], vec![], batch)));
            }
            let known_failing = batch[0].next_run().known_failing.clone();
            let trials: Vec<_> = batch
                .iter()
                .map(|item| {
                    let run = item.next_run();
                    let wall_clock = run.budget.wall_clock.as_millis();
                    VisitTrial {
                        mutant: run.mutant.0,
                        selection: run.tests.for_worker(),
                        step_budget: &run.budget.steps,
                        wall_clock_limit_ms: wall_clock.try_into().unwrap_or(u64::MAX),
                    }
                })
                .collect();
            let total_limit: Duration = batch
                .iter()
                .map(|item| item.next_run().budget.wall_clock)
                .sum();
            let request = VisitRun {
                file,
                known_failing: &known_failing,
                trials: &trials,
            };
            let start_time_before = worker.start_time();
            let started = Instant::now();
            let exchange = worker.visit(RunLoop::Stock, request, total_limit)?;
            let elapsed = started.elapsed();
            let timing = TraceTiming {
                worker: worker.number(),
                started: started - phase.started,
                elapsed,
                worker_start: worker.start_time() - start_time_before,
            };
            let reply = match &exchange {
                Exchange::Replied(reply) => reply,
                Exchange::Silent | Exchange::Stopped(_) => {
                    {
                        let mut log = phase.log();
                        log.totals.worker += elapsed;
                        for item in &batch {
                            log.trace.push(TracedRun::from_visit(
                                item.next_run(),
                                item.purpose(),
                                timing,
                                &exchange,
                                None,
                            ));
                        }
                    }
                    if matches!(exchange, Exchange::Silent) {
                        unusable_visit_files
                            .lock()
                            .expect("a worker thread does not panic")
                            .insert(file);
                    }
                    return Ok(Progress::Finished((vec![], vec![], batch)));
                }
            };
            let load_ms = reply.load_ms;
            let wall_ms = reply.wall_ms;
            {
                let by_mutant: BTreeMap<_, _> = reply
                    .trials
                    .iter()
                    .map(|trial| (MutantId(trial.mutant), trial))
                    .collect();
                let mut log = phase.log();
                log.totals.worker += elapsed;
                for item in &batch {
                    let run = item.next_run();
                    let trial = by_mutant.get(&run.mutant).copied();
                    log.trace.push(TracedRun::from_visit(
                        run,
                        item.purpose(),
                        timing,
                        &exchange,
                        trial,
                    ));
                }
            }
            let Exchange::Replied(reply) = exchange else {
                unreachable!()
            };
            let mut by_mutant: BTreeMap<_, _> = reply
                .trials
                .into_iter()
                .map(|trial| (MutantId(trial.mutant), trial))
                .collect();
            let mut closed_out = vec![];
            let mut suspected_out = vec![];
            let mut open_out = vec![];
            let mut executed = 0u32;
            for item in batch {
                let run = item.next_run().clone();
                let Some(trial) = by_mutant.remove(&run.mutant) else {
                    open_out.push(item);
                    continue;
                };
                match trial.outcome {
                    VisitTrialOutcome::NeedsSeparateLoad { .. } => open_out.push(item),
                    VisitTrialOutcome::Evidence(outcome) => {
                        executed += 1;
                        let end = RunEnd::Outcome(outcome.clone());
                        if !end.is_suspect_failure(&run) {
                            phase.log().outcomes.record(
                                run.file,
                                Some(run.mutant),
                                &run.tests,
                                &outcome,
                                reply.observed.as_deref(),
                            );
                        }
                        match item.after(end) {
                            MutantWork::Closed(closed) => closed_out.push(closed),
                            MutantWork::Open(next) | MutantWork::Interrupted(next) => {
                                open_out.push(next);
                            }
                            MutantWork::Suspected(suspect) => {
                                let is_first = claimed_checks
                                    .lock()
                                    .expect("a worker thread does not panic")
                                    .insert(suspect.covering().clone());
                                let check = if is_first {
                                    let end = phase.run(
                                        worker,
                                        suspect.run(),
                                        RunPurpose::SelectionCheck,
                                        true,
                                    )?;
                                    Some(Usability::from_run_with_no_mutant(&end))
                                } else {
                                    None
                                };
                                suspected_out.push((suspect, check));
                            }
                        }
                    }
                }
            }
            if executed > 0 {
                let mut log = phase.log();
                log.totals.runs += executed;
                log.totals.load += milliseconds(load_ms);
                log.totals.tests += milliseconds(wall_ms - load_ms);
            } else {
                unusable_visit_files
                    .lock()
                    .expect("a worker thread does not panic")
                    .insert(file);
            }
            Ok(Progress::Finished((closed_out, suspected_out, open_out)))
        })?;
        let mut suspects = vec![];
        for (closed_out, suspected_out, open_out) in batch_results {
            mutants.extend(closed_out);
            open.extend(open_out);
            for (suspect, check) in suspected_out {
                if let Some(usability) = check {
                    selections.insert(suspect.covering().clone(), usability);
                }
                suspects.push(suspect);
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
    while !open.is_empty() || !single_only.is_empty() {
        let work = batched_work_items(
            mem::take(&mut open),
            mem::take(&mut single_only),
            measured,
            known,
            pool.sleeping_workers(),
        );
        let finish_suspected = |worker: &mut Worker,
                                suspect: SuspectedMutant|
         -> Result<StoppedMutant, WorkerError> {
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
            Ok(StoppedMutant::Suspected(Box::new(suspect), check))
        };
        let stopped = pool.run_all(work, |worker, unit| match unit {
            WorkUnit::Single(mut open) => loop {
                let is_first_attempt = open.is_first_attempt();
                let end = phase.run(worker, open.next_run(), open.purpose(), is_first_attempt)?;
                match open.after(end) {
                    MutantWork::Open(next) => *open = next,
                    MutantWork::Interrupted(next) => {
                        return Ok(Progress::Interrupted(WorkUnit::Single(Box::new(next))));
                    }
                    MutantWork::Closed(closed) => {
                        return Ok(Progress::Finished(vec![StoppedMutant::Closed(closed)]));
                    }
                    MutantWork::Suspected(suspect) => {
                        return Ok(Progress::Finished(vec![finish_suspected(worker, suspect)?]));
                    }
                }
            },
            WorkUnit::Batch(batch) => {
                let outcomes = phase.run_batch(worker, &batch)?;
                let mut results = Vec::with_capacity(batch.len());
                for (open, end) in batch.into_iter().zip(outcomes) {
                    let Some(end) = end else {
                        results.push(StoppedMutant::Fallback(open));
                        continue;
                    };
                    match open.after(end) {
                        MutantWork::Open(next) => results.push(StoppedMutant::Requeue(next)),
                        MutantWork::Interrupted(open) => results.push(StoppedMutant::Fallback(open)),
                        MutantWork::Closed(closed) => results.push(StoppedMutant::Closed(closed)),
                        MutantWork::Suspected(suspect) => {
                            results.push(finish_suspected(worker, suspect)?);
                        }
                    }
                }
                Ok(Progress::Finished(results))
            }
        })?;
        let mut suspects = vec![];
        for mutant in stopped.into_iter().flatten() {
            match mutant {
                StoppedMutant::Closed(closed) => mutants.push(closed),
                StoppedMutant::Requeue(next) => open.push(next),
                StoppedMutant::Fallback(next) => single_only.push(next),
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

fn can_batch(
    open: &OpenMutant,
    measured: &BTreeMap<TestFileId, MeasuredFile>,
    known: &RunOutcomes,
) -> bool {
    let run = open.next_run();
    open.purpose() == RunPurpose::Evidence
        && open.is_first_attempt()
        && run.run_loop == RunLoop::Stock
        && measured[&run.file].can_batch_mutant(run.mutant)
        && known.find(run.file, Some(run.mutant), &run.tests).is_none()
}

fn batched_work_items(
    batchable_candidates: Vec<OpenMutant>,
    single_only: Vec<OpenMutant>,
    measured: &BTreeMap<TestFileId, MeasuredFile>,
    known: &RunOutcomes,
    sleeping_workers: u32,
) -> WorkItems<WorkUnit> {
    let mut by_file: BTreeMap<TestFileId, Vec<OpenMutant>> = BTreeMap::new();
    let mut singles = single_only;
    for open in batchable_candidates {
        if can_batch(&open, measured, known) {
            by_file.entry(open.next_run().file).or_default().push(open);
        } else {
            singles.push(open);
        }
    }
    let mut batches: Vec<Vec<OpenMutant>> = vec![];
    for (_, mut group) in by_file {
        while group.len() > STOCK_BATCH_SIZE {
            let rest = group.split_off(STOCK_BATCH_SIZE);
            batches.push(group);
            group = rest;
        }
        if group.len() >= 2 {
            batches.push(group);
        } else {
            singles.extend(group);
        }
    }
    let single_work = work_items(singles, measured, sleeping_workers);
    let busy = batches
        .into_iter()
        .map(WorkUnit::Batch)
        .chain(
            single_work
                .busy
                .into_iter()
                .map(|open| WorkUnit::Single(Box::new(open))),
        )
        .collect();
    let sleeping = single_work
        .sleeping
        .into_iter()
        .map(|open| WorkUnit::Single(Box::new(open)))
        .collect();
    WorkItems { busy, sleeping }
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
    busy.sort_by_key(|(_, open)| (open.next_run().run_loop, open.next_run().file));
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
        let timing = TraceTiming {
            worker: worker.number(),
            started: started - self.started,
            elapsed,
            worker_start: worker.start_time() - start_time_before,
        };
        trace.push(TracedRun::new(run, purpose, timing, &exchange));
        totals.runs += 1;
        totals.worker += elapsed;
        Ok(match exchange {
            Exchange::Replied(reply) => {
                totals.load += milliseconds(reply.load_ms);
                totals.tests += milliseconds(reply.wall_ms - reply.load_ms);
                let end = RunEnd::Outcome(reply.outcome.clone());
                let is_confirmation = purpose == RunPurpose::Confirmation;
                if is_first_attempt && !is_confirmation && !end.is_suspect_failure(run) {
                    outcomes.record(
                        run.file,
                        active,
                        &run.tests,
                        &reply.outcome,
                        reply.observed.as_deref(),
                    );
                }
                end
            }
            Exchange::Silent => RunEnd::NoAnswer,
            Exchange::Stopped(exit) => RunEnd::WorkerStopped(exit),
        })
    }

    fn run_batch(
        &self,
        worker: &mut Worker,
        batch: &[OpenMutant],
    ) -> Result<Vec<Option<RunEnd>>, WorkerError> {
        let file = batch[0].next_run().file;
        let wall_clock: Duration = batch
            .iter()
            .map(|open| open.next_run().budget.wall_clock)
            .sum();
        let mutants: Vec<BatchMutant<'_>> = batch
            .iter()
            .map(|open| {
                let run = open.next_run();
                BatchMutant {
                    mutant: run.mutant.0,
                    selection: run.tests.for_worker(),
                    known_failing: &run.known_failing,
                    step_budget: &run.budget.steps,
                }
            })
            .collect();
        let request = EvidenceBatchRun {
            file,
            mutants: &mutants,
            wall_clock_limit_ms: wall_clock.as_millis().try_into().unwrap_or(u64::MAX),
        };
        let start_time_before = worker.start_time();
        let started = Instant::now();
        let exchange = worker.evidence_batch(RunLoop::Stock, request, wall_clock)?;
        let elapsed = started.elapsed();
        let timing = TraceTiming {
            worker: worker.number(),
            started: started - self.started,
            elapsed,
            worker_start: worker.start_time() - start_time_before,
        };
        let RunLog {
            totals,
            trace,
            outcomes,
        } = &mut *self.log();
        totals.runs += 1;
        totals.worker += elapsed;
        let mut results = vec![None; batch.len()];
        if let Exchange::Replied(reply) = &exchange {
            totals.load += milliseconds(reply.load_ms);
            totals.tests += milliseconds(reply.wall_ms - reply.load_ms);
            let by_mutant: BTreeMap<_, _> = reply
                .results
                .iter()
                .map(|result| (result.mutant, result))
                .collect();
            for (open, slot) in batch.iter().zip(&mut results) {
                let run = open.next_run();
                let result = by_mutant.get(&run.mutant.0).copied();
                trace.push(TracedRun::from_batch(
                    run,
                    open.purpose(),
                    timing,
                    &exchange,
                    result,
                ));
                if let Some(outcome) = result.and_then(|item| item.outcome.clone()) {
                    let end = RunEnd::Outcome(outcome.clone());
                    if !end.is_suspect_failure(run) {
                        outcomes.record(
                            run.file,
                            Some(run.mutant),
                            &run.tests,
                            &outcome,
                            reply.observed.as_deref(),
                        );
                    }
                    *slot = Some(end);
                }
            }
        } else {
            for open in batch {
                trace.push(TracedRun::from_batch(
                    open.next_run(),
                    open.purpose(),
                    timing,
                    &exchange,
                    None,
                ));
            }
        }
        Ok(results)
    }
}
