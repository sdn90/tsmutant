use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::oracle::error::OracleError;
use crate::oracle::interrupt::Interrupt;

pub fn map_in_parallel<W: Send, I: Sync, T: Send>(
    workers: &mut [W],
    items: &[I],
    interrupt: &Interrupt,
    work: impl Fn(&mut W, &I) -> Result<T, OracleError> + Sync,
) -> Result<Vec<T>, OracleError> {
    let next = AtomicUsize::new(0);
    let run_worker = |worker: &mut W| {
        let mut done = vec![];
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(index) else {
                return Ok(done);
            };
            if interrupt.is_raised() {
                return Err(OracleError::Interrupted);
            }
            match work(worker, item) {
                Ok(value) => done.push((index, value)),
                Err(error) => {
                    interrupt.raise();
                    return Err(error);
                }
            }
        }
    };
    let finished: Vec<Result<Vec<_>, _>> = thread::scope(|scope| {
        let handles: Vec<_> = workers
            .iter_mut()
            .map(|worker| scope.spawn(|| run_worker(worker)))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("an oracle worker does not panic"))
            .collect()
    });
    let mut values = vec![];
    let mut interrupted = false;
    for result in finished {
        match result {
            Ok(done) => values.extend(done),
            Err(OracleError::Interrupted) => interrupted = true,
            Err(error) => return Err(error),
        }
    }
    if interrupted {
        return Err(OracleError::Interrupted);
    }
    values.sort_by_key(|&(index, _)| index);
    Ok(values.into_iter().map(|(_, value)| value).collect())
}
