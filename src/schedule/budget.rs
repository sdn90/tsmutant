use std::time::Duration;

use crate::baseline::cost::RunCounts;
use crate::workers::protocol::CountsByTest;

const STEP_FACTOR: u64 = 10;
const STEP_MARGIN: u64 = 20_000;
const TIMER_FACTOR: u64 = 5;
const TIMER_MARGIN: u64 = 20;
const WALL_CLOCK_FACTOR: u32 = 5;
const WALL_CLOCK_MARGIN: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunBudget {
    pub steps: CountsByTest,
    pub timers: CountsByTest,
    pub wall_clock: Duration,
}

impl RunBudget {
    pub fn for_baseline(wall: Duration, counts: RunCounts) -> Self {
        Self {
            steps: counts.steps.into_budget(STEP_FACTOR, STEP_MARGIN),
            timers: counts.timers.into_budget(TIMER_FACTOR, TIMER_MARGIN),
            wall_clock: wall * WALL_CLOCK_FACTOR + WALL_CLOCK_MARGIN,
        }
    }
}
