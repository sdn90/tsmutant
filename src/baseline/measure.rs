use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use crate::baseline::file::{Baseline, MeasuredFile};
use crate::baseline::run::{CompletedRun, ExclusionReason};
use crate::suite::file::TestFileId;
use crate::workers::error::WorkerError;
use crate::workers::pool::{Exchange, Progress, WorkItems, Worker, WorkerPool};
use crate::workers::protocol::ObservedInputs;
use crate::workers::run_loop::RunLoop;

const RUNS_OF_EACH_FILE: usize = 2;
const BASELINE_LIMIT: Duration = Duration::from_secs(600);

#[derive(Clone, Copy)]
enum BaselineWork {
    First(TestFileId),
    AfterWorkerStop(TestFileId),
}

struct MeasuredRun {
    file: TestFileId,
    is_after_worker_stop: bool,
    run: Result<CompletedRun, ExclusionReason>,
    observed: Option<Box<ObservedInputs>>,
}

pub fn measure_baseline(
    pool: &mut WorkerPool,
    run_loop: RunLoop,
    files: &[TestFileId],
) -> Result<Baseline, WorkerError> {
    let work = WorkItems {
        busy: files
            .repeat(RUNS_OF_EACH_FILE)
            .into_iter()
            .map(BaselineWork::First)
            .collect(),
        sleeping: VecDeque::new(),
    };
    let runs = pool.run_all(work, |worker, work| {
        run_file(worker, run_loop, work, BASELINE_LIMIT)
    })?;
    Ok(compare_runs(runs))
}

fn run_file(
    worker: &mut Worker,
    run_loop: RunLoop,
    work: BaselineWork,
    limit: Duration,
) -> Result<Progress<BaselineWork, MeasuredRun>, WorkerError> {
    let (BaselineWork::First(file) | BaselineWork::AfterWorkerStop(file)) = work;
    let (run, observed) = match (worker.baseline(run_loop, file, limit)?, work) {
        (Exchange::Replied(mut reply), _) => {
            let observed = reply.observed.take();
            (CompletedRun::from_reply(reply), observed)
        }
        (Exchange::Silent, _) => (Err(ExclusionReason::NoAnswer), None),
        (Exchange::Stopped(_), BaselineWork::First(_)) => {
            return Ok(Progress::Interrupted(BaselineWork::AfterWorkerStop(file)));
        }
        (Exchange::Stopped(exit), BaselineWork::AfterWorkerStop(_)) => (Err(exit.into()), None),
    };
    Ok(Progress::Finished(MeasuredRun {
        file,
        is_after_worker_stop: matches!(work, BaselineWork::AfterWorkerStop(_)),
        run,
        observed,
    }))
}

fn compare_runs(runs: Vec<MeasuredRun>) -> Baseline {
    let mut baseline = Baseline::default();
    let mut first_runs: BTreeMap<TestFileId, CompletedRun> = BTreeMap::new();
    let mut files_not_observed = BTreeSet::new();
    for MeasuredRun {
        file,
        is_after_worker_stop,
        run,
        observed,
    } in runs
    {
        match observed {
            Some(observed) => baseline.observed.entry(file).or_default().merge(&observed),
            None => {
                files_not_observed.insert(file);
            }
        }
        if is_after_worker_stop {
            baseline.interrupted.insert(file);
        }
        match run {
            Err(reason) => {
                baseline.excluded.entry(file).or_insert(reason);
            }
            Ok(run) => match first_runs.remove(&file) {
                Some(first) => match MeasuredFile::from_two_runs(first, &run) {
                    Ok(measured) => {
                        baseline.measured.insert(file, measured);
                    }
                    Err(reason) => {
                        baseline.excluded.insert(file, reason);
                    }
                },
                None => {
                    first_runs.insert(file, run);
                }
            },
        }
    }
    baseline
        .observed
        .retain(|file, _| !files_not_observed.contains(file));
    baseline
}
