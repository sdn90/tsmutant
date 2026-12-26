use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Barrier;
use std::thread::sleep;
use std::time::{Duration, Instant};

use rustix::process::{Pid, test_kill_process};
use tempfile::TempDir;

use crate::suite::file::TestFileId;
use crate::workers::error::WorkerError;
use crate::workers::files::HarnessFiles;
use crate::workers::pool::{Exchange, Progress, WorkItems, WorkerPool};
use crate::workers::process::{WorkerExit, WorkerKind, WorkerLaunch};
use crate::workers::protocol::{BaselineOutcome, BaselineReply};
use crate::workers::run_loop::RunLoop;

const NODE_LIMIT: Duration = Duration::from_secs(30);
const SHORT_LIMIT: Duration = Duration::from_millis(300);

const CLEAN: TestFileId = TestFileId(0);
const DIRTY: TestFileId = TestFileId(1);
const CRASH: TestFileId = TestFileId(2);
const REFUSE: TestFileId = TestFileId(3);
const SILENT: TestFileId = TestFileId(4);
const MALFORMED: TestFileId = TestFileId(5);
const OTHER_REQUEST: TestFileId = TestFileId(6);

const FAKE_WORKER: &str = r#"
import { connect } from 'node:net';
import { createInterface } from 'node:readline';
const port = process.argv.find((option) => option.startsWith('--port=')).slice(7);
const socket = connect(Number(port), '127.0.0.1');
const send = (reply) => socket.write(JSON.stringify(reply) + '\n');
const answer = (request, kind) =>
  send({
    kind: 'baseline', request, loadMs: 1, wallMs: 2, cpuMs: 1, idleMs: 0, process: { kind, reasons: [] },
    outcome: { kind: 'unsupported', reason: String(process.pid) },
  });
const actions = [
  (request) => answer(request, 'clean'),
  (request) => answer(request, 'dirty'),
  () => process.kill(process.pid, 'SIGKILL'),
  () => { process.stderr.write('broken harness'); process.exit(1); },
  () => { for (;;); },
  () => send({ kind: 'nonsense' }),
  (request) => answer(request + 1, 'clean'),
];
send({ kind: 'ready' });
for await (const line of createInterface({ input: socket })) {
  const { request, file } = JSON.parse(line);
  actions[file](request);
}
"#;

fn pool_of(size: usize, program: &str) -> (TempDir, WorkerPool) {
    let directory = TempDir::new().unwrap();
    let file = directory.path().join("worker.mjs");
    fs::write(&file, program).unwrap();
    let launch = WorkerLaunch {
        program: file,
        build: directory.path().into(),
        kind: WorkerKind::Fast {
            settings: directory.path().into(),
        },
    };
    let size = NonZeroUsize::new(size).unwrap();
    let mut pool = WorkerPool::new(size, directory.path());
    pool.add_run_loop(launch);
    (directory, pool)
}

const LANE_WITH_A_BUSY_TEST_WORKER: &str = r#"
import { spawn } from 'node:child_process';
import { connect } from 'node:net';
import { createInterface } from 'node:readline';
const port = process.argv.find((option) => option.startsWith('--port=')).slice(7);
const testWorker = spawn(process.execPath, ['-e', 'for (;;);'], { stdio: 'ignore' });
const socket = connect(Number(port), '127.0.0.1');
socket.write('{ "kind": "ready" }\n');
for await (const line of createInterface({ input: socket })) {
  const { request } = JSON.parse(line);
  socket.write(JSON.stringify({
    kind: 'baseline', request, loadMs: 1, wallMs: 2, cpuMs: 1, idleMs: 0, process: { kind: 'clean' },
    outcome: { kind: 'unsupported', reason: String(testWorker.pid) },
  }) + '\n');
}
"#;

fn busy<Item>(items: impl IntoIterator<Item = Item>) -> WorkItems<Item> {
    WorkItems {
        busy: items.into_iter().collect(),
        sleeping: VecDeque::new(),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Replied,
    Silent,
    Stopped(WorkerExit),
}

fn ask_each(files: &[TestFileId], limit: Duration) -> Result<(Vec<Seen>, u32), WorkerError> {
    let (_directory, mut pool) = pool_of(1, FAKE_WORKER);
    let seen = pool.run_all(busy(files.iter().copied()), |worker, file| {
        Ok(Progress::<TestFileId, _>::Finished(
            match worker.baseline(RunLoop::Fast, file, limit)? {
                Exchange::Replied(_) => Seen::Replied,
                Exchange::Silent => Seen::Silent,
                Exchange::Stopped(exit) => Seen::Stopped(exit),
            },
        ))
    })?;
    Ok((seen, pool.starts()))
}

#[test]
fn a_clean_worker_stays_and_a_dirty_one_is_replaced() {
    let (seen, starts) = ask_each(&[CLEAN, CLEAN, DIRTY, CLEAN], NODE_LIMIT).unwrap();
    assert_eq!(seen, [const { Seen::Replied }; 4]);
    assert_eq!(starts, 2);
}

#[test]
fn a_worker_that_stops_is_replaced_and_its_exit_is_known() {
    let (seen, starts) = ask_each(&[CRASH, REFUSE, CLEAN], NODE_LIMIT).unwrap();
    let refused = WorkerExit::Refused {
        errors: "broken harness".into(),
    };
    assert_eq!(
        seen,
        [
            Seen::Stopped(WorkerExit::Crashed),
            Seen::Stopped(refused),
            Seen::Replied
        ]
    );
    assert_eq!(starts, 3);
}

#[test]
fn the_test_workers_of_a_stock_lane_end_with_the_lane() {
    let directory = TempDir::new().unwrap();
    let program = directory.path().join("lane.mjs");
    fs::write(&program, LANE_WITH_A_BUSY_TEST_WORKER).unwrap();
    let launch = WorkerLaunch {
        program,
        build: directory.path().into(),
        kind: WorkerKind::Stock {
            instrumented_source: directory.path().into(),
        },
    };
    let mut pool = WorkerPool::new(NonZeroUsize::MIN, directory.path());
    pool.add_run_loop(launch);
    let replies = pool.run_all(busy([CLEAN]), |lane, file| {
        Ok(Progress::<TestFileId, _>::Finished(lane.baseline(
            RunLoop::Stock,
            file,
            NODE_LIMIT,
        )?))
    });
    let Exchange::Replied(BaselineReply {
        outcome: BaselineOutcome::Unsupported { reason },
        ..
    }) = &replies.unwrap()[0]
    else {
        panic!("the lane gave no number of its test worker");
    };
    let test_worker = Pid::from_raw(reason.parse().unwrap()).unwrap();
    assert!(test_kill_process(test_worker).is_ok());
    drop(pool);
    let deadline = Instant::now() + NODE_LIMIT;
    while test_kill_process(test_worker).is_ok() {
        assert!(Instant::now() < deadline, "the test worker still runs");
        sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_worker_that_does_not_answer_in_time_is_replaced() {
    let started = Instant::now();
    let (seen, starts) = ask_each(&[SILENT, SILENT], SHORT_LIMIT).unwrap();
    assert_eq!(seen, [Seen::Silent, Seen::Silent]);
    assert_eq!(starts, 2);
    assert!(started.elapsed() >= SHORT_LIMIT * 2);
}

#[test]
fn a_reply_outside_the_protocol_is_an_error() {
    assert!(matches!(
        ask_each(&[MALFORMED], NODE_LIMIT),
        Err(WorkerError::Reply { .. })
    ));
    assert!(matches!(
        ask_each(&[OTHER_REQUEST], NODE_LIMIT),
        Err(WorkerError::WrongReply)
    ));
}

#[test]
fn a_worker_that_stops_before_it_is_ready_is_an_error_with_its_text() {
    let (_directory, mut pool) = pool_of(1, "throw new Error('bad start');");
    let result = pool.run_all(busy([CLEAN]), |worker, file| {
        worker.baseline(RunLoop::Fast, file, NODE_LIMIT)?;
        Ok(Progress::<_, ()>::Finished(()))
    });
    assert!(matches!(result, Err(WorkerError::NotReady(text)) if text.contains("bad start")));
}

#[test]
fn interrupted_items_run_again_until_each_one_is_finished() {
    let (_directory, mut pool) = pool_of(4, "");
    let mut finished = pool
        .run_all(
            busy((0..100).map(|item| (item, 0))),
            |_, (item, attempt)| {
                Ok(if attempt < item % 4 {
                    Progress::Interrupted((item, attempt + 1))
                } else {
                    Progress::Finished((item, attempt))
                })
            },
        )
        .unwrap();
    finished.sort_unstable();
    let expected: Vec<_> = (0..100).map(|item| (item, item % 4)).collect();
    assert_eq!(finished, expected);
}

#[test]
fn sleeping_items_run_beside_busy_items_and_busy_items_get_no_extra_worker() {
    let (_directory, mut pool) = pool_of(1, "");
    let both_run = Barrier::new(2);
    let items = WorkItems {
        busy: VecDeque::from(["meets", "busy", "busy"]),
        sleeping: VecDeque::from(["meets"]),
    };
    let mut finished = pool
        .run_all(items, |worker, item| {
            if item == "meets" {
                both_run.wait();
            }
            Ok(Progress::<&str, _>::Finished((item, worker.number() > 0)))
        })
        .unwrap();
    finished.sort_unstable();
    assert_eq!(
        finished,
        [
            ("busy", false),
            ("busy", false),
            ("meets", false),
            ("meets", true)
        ]
    );
}

#[test]
fn each_file_that_the_worker_can_load_is_in_the_binary() {
    let directory = TempDir::new().unwrap();
    HarnessFiles::write(directory.path().into()).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("harness");
    let written = files_below(directory.path());
    let expected = files_below(&source)
        .into_iter()
        .filter(|file| {
            let is_development = ["dev/", "tests/", "node_modules/"]
                .iter()
                .any(|folder| file.starts_with(folder));
            file == "package.json" || (file.ends_with(".ts") && !is_development)
        })
        .collect();
    assert_eq!(written, expected);
}

fn files_below(root: &Path) -> BTreeSet<String> {
    let mut files = BTreeSet::new();
    let mut directories = vec![root.to_owned()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let inside = path.strip_prefix(root).unwrap();
                files.insert(inside.to_str().unwrap().to_owned());
            } else if !path.ends_with("node_modules") {
                directories.push(path);
            }
        }
    }
    files
}
