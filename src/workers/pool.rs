use std::collections::{BTreeMap, VecDeque};
use std::mem;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::suite::file::TestFileId;
use crate::workers::error::WorkerError;
use crate::workers::process::{Answer, WorkerExit, WorkerLaunch, WorkerProcess};
use crate::workers::protocol::{
    BaselineReply, Command, EvidenceBatchReply, EvidenceBatchRun, EvidenceReply, EvidenceRun,
    ProcessState, Reply, RequestedRun, VisitReply, VisitRun,
};
use crate::workers::run_loop::RunLoop;

pub enum Exchange<T> {
    Replied(T),
    Silent,
    Stopped(WorkerExit),
}

enum ProcessSlot {
    Vacant,
    Running(WorkerProcess),
}

struct LoopSlot {
    launch: Arc<WorkerLaunch>,
    error_log: PathBuf,
    process: ProcessSlot,
}

const SLEEPING_WORKERS_PER_JOB: usize = 2;

pub struct Worker {
    number: usize,
    slots: BTreeMap<RunLoop, LoopSlot>,
    starts: u32,
    start_time: Duration,
    requests: u32,
}

impl Worker {
    pub fn number(&self) -> usize {
        self.number
    }

    pub fn start_time(&self) -> Duration {
        self.start_time
    }

    pub fn baseline(
        &mut self,
        run_loop: RunLoop,
        file: TestFileId,
        limit: Duration,
    ) -> Result<Exchange<BaselineReply>, WorkerError> {
        let run = RequestedRun::Baseline { file };
        self.ask(run_loop, run, limit, |reply| match reply {
            Reply::Baseline(reply) => Some((reply.request, reply)),
            _ => None,
        })
    }

    pub fn evidence(
        &mut self,
        run_loop: RunLoop,
        run: EvidenceRun<'_>,
        wall_clock_limit: Duration,
    ) -> Result<Exchange<EvidenceReply>, WorkerError> {
        let limit = wall_clock_limit + run_loop.answer_grace();
        let run = RequestedRun::Evidence(run);
        self.ask(run_loop, run, limit, |reply| match reply {
            Reply::Evidence(reply) => Some((reply.request, reply)),
            _ => None,
        })
    }

    pub fn evidence_batch(
        &mut self,
        run_loop: RunLoop,
        run: EvidenceBatchRun<'_>,
        wall_clock_limit: Duration,
    ) -> Result<Exchange<EvidenceBatchReply>, WorkerError> {
        let limit = wall_clock_limit + run_loop.answer_grace();
        let run = RequestedRun::EvidenceBatch(run);
        self.ask(run_loop, run, limit, |reply| match reply {
            Reply::EvidenceBatch(reply) => Some((reply.request, reply)),
            _ => None,
        })
    }

    pub fn visit(
        &mut self,
        run_loop: RunLoop,
        run: VisitRun<'_>,
        wall_clock_limit: Duration,
    ) -> Result<Exchange<VisitReply>, WorkerError> {
        let limit = wall_clock_limit + run_loop.answer_grace();
        let run = RequestedRun::Visit(run);
        self.ask(run_loop, run, limit, |reply| match reply {
            Reply::Visit(reply) => Some((reply.request, reply)),
            _ => None,
        })
    }

    fn ask<T>(
        &mut self,
        run_loop: RunLoop,
        run: RequestedRun<'_>,
        limit: Duration,
        expected: impl FnOnce(Reply) -> Option<(u32, T)>,
    ) -> Result<Exchange<T>, WorkerError> {
        self.requests += 1;
        let request = self.requests;
        let slot = self
            .slots
            .get_mut(&run_loop)
            .expect("the pool has the run loop of each test file");
        let mut process = match mem::replace(&mut slot.process, ProcessSlot::Vacant) {
            ProcessSlot::Running(process) => process,
            ProcessSlot::Vacant => {
                self.starts += 1;
                let started = Instant::now();
                let process = WorkerProcess::start(&slot.launch, &slot.error_log)?;
                self.start_time += started.elapsed();
                process
            }
        };
        let reply = match process.ask(&Command { request, run }, limit)? {
            Answer::Reply(reply) => reply,
            Answer::Silent => return Ok(Exchange::Silent),
            Answer::Stopped(exit) => return Ok(Exchange::Stopped(exit)),
        };
        if reply.process() == ProcessState::Clean {
            slot.process = ProcessSlot::Running(process);
        }
        match expected(reply) {
            Some((answered, reply)) if answered == request => Ok(Exchange::Replied(reply)),
            _ => Err(WorkerError::WrongReply),
        }
    }
}

pub struct WorkerPool {
    busy: Vec<Worker>,
    sleeping: Vec<Worker>,
    log_directory: PathBuf,
}

pub struct WorkItems<Item> {
    pub busy: VecDeque<Item>,
    pub sleeping: VecDeque<Item>,
}

#[derive(Clone, Copy)]
enum Lane {
    Busy,
    Sleeping,
}

pub enum Progress<Item, Done> {
    Interrupted(Item),
    Finished(Done),
}

impl WorkerPool {
    pub fn new(jobs: NonZeroUsize, log_directory: &Path) -> Self {
        let worker = |number| Worker {
            number,
            slots: BTreeMap::new(),
            starts: 0,
            start_time: Duration::ZERO,
            requests: 0,
        };
        let jobs = jobs.get();
        Self {
            busy: (0..jobs).map(worker).collect(),
            sleeping: (jobs..jobs + jobs * SLEEPING_WORKERS_PER_JOB)
                .map(worker)
                .collect(),
            log_directory: log_directory.into(),
        }
    }

    pub fn add_run_loop(&mut self, launch: WorkerLaunch) {
        let run_loop = launch.kind.run_loop();
        let launch = Arc::new(launch);
        for worker in self.busy.iter_mut().chain(&mut self.sleeping) {
            let log = format!("worker-{}-{run_loop:?}.log", worker.number);
            let slot = LoopSlot {
                launch: launch.clone(),
                error_log: self.log_directory.join(log),
                process: ProcessSlot::Vacant,
            };
            worker.slots.insert(run_loop, slot);
        }
    }

    pub fn sleeping_workers(&self) -> u32 {
        self.sleeping
            .len()
            .try_into()
            .expect("the number of workers is small")
    }

    pub fn starts(&self) -> u32 {
        self.busy
            .iter()
            .chain(&self.sleeping)
            .map(|worker| worker.starts)
            .sum()
    }

    pub fn run_all<Item: Send, Done: Send>(
        &mut self,
        items: WorkItems<Item>,
        work: impl Fn(&mut Worker, Item) -> Result<Progress<Item, Done>, WorkerError> + Sync,
    ) -> Result<Vec<Done>, WorkerError> {
        let queue = Queue(Mutex::new(items));
        let drain = |worker: &mut Worker, lane: Lane| {
            let mut finished = vec![];
            while let Some(item) = queue.take(lane) {
                match work(worker, item) {
                    Ok(Progress::Finished(done)) => finished.push(done),
                    Ok(Progress::Interrupted(item)) => queue.put_back(lane, item),
                    Err(error) => {
                        queue.clear();
                        return Err(error);
                    }
                }
            }
            Ok(finished)
        };
        let results: Vec<_> = thread::scope(|scope| {
            let drain = &drain;
            let busy = self.busy.iter_mut().map(|worker| (worker, Lane::Busy));
            let sleeping = self
                .sleeping
                .iter_mut()
                .map(|worker| (worker, Lane::Sleeping));
            let threads: Vec<_> = busy
                .chain(sleeping)
                .map(|(worker, lane)| scope.spawn(move || drain(worker, lane)))
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().expect("a worker thread does not panic"))
                .collect()
        });
        let mut finished = vec![];
        for result in results {
            finished.extend(result?);
        }
        Ok(finished)
    }
}

struct Queue<Item>(Mutex<WorkItems<Item>>);

impl<Item> Queue<Item> {
    fn take(&self, lane: Lane) -> Option<Item> {
        let mut items = self.items();
        match lane {
            Lane::Busy => items
                .busy
                .pop_front()
                .or_else(|| items.sleeping.pop_front()),
            Lane::Sleeping => items.sleeping.pop_front(),
        }
    }

    fn put_back(&self, lane: Lane, item: Item) {
        let mut items = self.items();
        match lane {
            Lane::Busy => items.busy.push_back(item),
            Lane::Sleeping => items.sleeping.push_back(item),
        }
    }

    fn clear(&self) {
        let mut items = self.items();
        items.busy.clear();
        items.sleeping.clear();
    }

    fn items(&self) -> MutexGuard<'_, WorkItems<Item>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
