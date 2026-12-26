use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::oracle::error::OracleError;
use crate::oracle::interrupt::Interrupt;

const POLL_INTERVAL: Duration = Duration::from_millis(5);

struct ProcessGroup(Child);

impl Drop for ProcessGroup {
    fn drop(&mut self) {
        let _ = kill_process_group(Pid::from_child(&self.0), Signal::KILL);
        let _ = self.0.wait();
    }
}

pub fn run_until_silent(
    limit: Duration,
    progress: impl Fn() -> u64,
    interrupt: &Interrupt,
    program: &'static str,
    command: &mut Command,
) -> Result<Option<ExitStatus>, OracleError> {
    let failed = |error| OracleError::Program { program, error };
    let mut last_progress = (progress(), Instant::now());
    let mut group = ProcessGroup(command.process_group(0).spawn().map_err(failed)?);
    loop {
        if let Some(status) = group.0.try_wait().map_err(failed)? {
            return Ok(Some(status));
        }
        if interrupt.is_raised() {
            return Err(OracleError::Interrupted);
        }
        let current = progress();
        if current != last_progress.0 {
            last_progress = (current, Instant::now());
        }
        if last_progress.1.elapsed() >= limit {
            return Ok(None);
        }
        thread::sleep(POLL_INTERVAL);
    }
}
