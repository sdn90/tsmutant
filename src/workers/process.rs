use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::workers::error::WorkerError;
use crate::workers::protocol::{Command, Reply};
use crate::workers::run_loop::RunLoop;

const START_LIMIT: Duration = Duration::from_secs(60);
const EXIT_LIMIT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(1);
const SHOWN_ERROR_BYTES: usize = 4096;

#[derive(Debug)]
pub struct WorkerLaunch {
    pub program: PathBuf,
    pub build: PathBuf,
    pub kind: WorkerKind,
}

#[derive(Debug)]
pub enum WorkerKind {
    Fast { settings: PathBuf },
    Stock { instrumented_source: PathBuf },
}

impl WorkerKind {
    pub fn run_loop(&self) -> RunLoop {
        match self {
            Self::Fast { .. } => RunLoop::Fast,
            Self::Stock { .. } => RunLoop::Stock,
        }
    }

    fn option(&self) -> OsString {
        match self {
            Self::Fast { settings } => option("--settings=", settings),
            Self::Stock {
                instrumented_source,
            } => option("--instrumented-source=", instrumented_source),
        }
    }
}

fn option(name: &str, path: &Path) -> OsString {
    let mut option = OsString::from(name);
    option.push(path);
    option
}

pub struct WorkerProcess {
    child: NodeProcess,
    connection: BufReader<TcpStream>,
    error_log: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerExit {
    Crashed,
    Refused { errors: String },
}

pub enum Answer {
    Reply(Reply),
    Silent,
    Stopped(WorkerExit),
}

impl WorkerProcess {
    pub fn start(launch: &WorkerLaunch, error_log: &Path) -> Result<Self, WorkerError> {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(WorkerError::Connection)?;
        let port = listener.local_addr().map_err(WorkerError::Connection)?;
        let errors =
            File::create(error_log).map_err(|error| WorkerError::file(error_log, error))?;
        let mut program = Program::new("node");
        program
            .arg(&launch.program)
            .arg(format!("--port={}", port.port()))
            .arg(option("--build=", &launch.build))
            .arg(launch.kind.option())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors);
        let mut child = NodeProcess::spawn(&mut program, &launch.kind)?;
        let stream = accept_connection(&listener, &mut child, error_log)?;
        stream.set_nodelay(true).map_err(WorkerError::Connection)?;
        let mut process = Self {
            child,
            connection: BufReader::new(stream),
            error_log: error_log.into(),
        };
        match process.receive(START_LIMIT)? {
            Answer::Reply(Reply::Ready) => Ok(process),
            Answer::Reply(_) => Err(WorkerError::WrongReply),
            Answer::Silent => Err(WorkerError::NotReady("no answer".into())),
            Answer::Stopped(_) => Err(WorkerError::NotReady(last_errors(error_log))),
        }
    }

    pub fn ask(&mut self, command: &Command<'_>, limit: Duration) -> Result<Answer, WorkerError> {
        let mut line = serde_json::to_vec(command).expect("a command has only text keys");
        line.push(b'\n');
        if self.connection.get_mut().write_all(&line).is_err() {
            return Ok(Answer::Stopped(self.exit()));
        }
        self.receive(limit)
    }

    fn receive(&mut self, limit: Duration) -> Result<Answer, WorkerError> {
        let deadline = Instant::now() + limit;
        let mut line = vec![];
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(Answer::Silent);
            }
            self.connection
                .get_ref()
                .set_read_timeout(Some(left))
                .map_err(WorkerError::Connection)?;
            match self.connection.read_until(b'\n', &mut line) {
                Ok(_) if line.ends_with(b"\n") => break,
                Err(error) if is_unfinished(&error) => {}
                Ok(_) | Err(_) => return Ok(Answer::Stopped(self.exit())),
            }
        }
        match serde_json::from_slice(&line) {
            Ok(reply) => Ok(Answer::Reply(reply)),
            Err(error) => Err(WorkerError::Reply {
                line: String::from_utf8_lossy(&line).chars().take(300).collect(),
                error,
            }),
        }
    }

    fn exit(&mut self) -> WorkerExit {
        let deadline = Instant::now() + EXIT_LIMIT;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.child.try_wait() {
                return self.describe_exit(status);
            }
            sleep(POLL_INTERVAL);
        }
        WorkerExit::Refused {
            errors: format!(
                "the worker closed its connection\n{}",
                last_errors(&self.error_log)
            ),
        }
    }

    fn describe_exit(&self, status: ExitStatus) -> WorkerExit {
        match status.code() {
            None => WorkerExit::Crashed,
            Some(_) => WorkerExit::Refused {
                errors: last_errors(&self.error_log),
            },
        }
    }
}

struct NodeProcess {
    child: Child,
    leads_group: bool,
}

impl NodeProcess {
    fn spawn(program: &mut Program, kind: &WorkerKind) -> Result<Self, WorkerError> {
        let leads_group = matches!(kind, WorkerKind::Stock { .. });
        if leads_group {
            program.process_group(0);
        }
        let child = program.spawn().map_err(WorkerError::Launch)?;
        Ok(Self { child, leads_group })
    }
}

impl Drop for NodeProcess {
    fn drop(&mut self) {
        if self.leads_group {
            let _ = kill_process_group(Pid::from_child(&self.child), Signal::KILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn accept_connection(
    listener: &TcpListener,
    child: &mut NodeProcess,
    error_log: &Path,
) -> Result<TcpStream, WorkerError> {
    listener
        .set_nonblocking(true)
        .map_err(WorkerError::Connection)?;
    let deadline = Instant::now() + START_LIMIT;
    while Instant::now() < deadline {
        match listener.accept() {
            Ok((stream, _)) => {
                stream
                    .set_nonblocking(false)
                    .map_err(WorkerError::Connection)?;
                return Ok(stream);
            }
            Err(error) if is_unfinished(&error) => {}
            Err(error) => return Err(WorkerError::Connection(error)),
        }
        if let Ok(Some(_)) = child.child.try_wait() {
            return Err(WorkerError::NotReady(last_errors(error_log)));
        }
        sleep(POLL_INTERVAL);
    }
    Err(WorkerError::NotReady("no connection".into()))
}

fn is_unfinished(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
    )
}

fn last_errors(log: &Path) -> String {
    let bytes = fs::read(log).unwrap_or_default();
    let shown = &bytes[bytes.len().saturating_sub(SHOWN_ERROR_BYTES)..];
    String::from_utf8_lossy(shown).trim().into()
}
