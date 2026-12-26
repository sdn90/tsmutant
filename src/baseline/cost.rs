use std::iter::Sum;
use std::ops::Add;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::workers::protocol::{CountsByTest, Reach};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunCost {
    pub steps: u64,
    pub timers: u64,
    pub wall: Duration,
}

impl RunCost {
    pub fn new(reach: &Reach, wall: Duration) -> Self {
        Self {
            steps: reach.steps.saturating_add(reach.evaluations),
            timers: reach.timers,
            wall,
        }
    }

    pub fn largest(self, other: Self) -> Self {
        Self {
            steps: self.steps.max(other.steps),
            timers: self.timers.max(other.timers),
            wall: self.wall.max(other.wall),
        }
    }
}

impl Add for RunCost {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            steps: self.steps.saturating_add(other.steps),
            timers: self.timers.saturating_add(other.timers),
            wall: self.wall + other.wall,
        }
    }
}

impl Sum for RunCost {
    fn sum<I: Iterator<Item = Self>>(costs: I) -> Self {
        costs.fold(Self::default(), Self::add)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunCounts {
    pub steps: CountsByTest,
    pub timers: CountsByTest,
}

impl RunCounts {
    pub fn outside_tests(cost: RunCost) -> Self {
        Self {
            steps: CountsByTest::outside_tests(cost.steps),
            timers: CountsByTest::outside_tests(cost.timers),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessorUse {
    pub cpu: Duration,
    pub idle: Duration,
}

impl ProcessorUse {
    pub fn is_mostly_idle(self) -> bool {
        self.idle > self.cpu
    }
}

impl Add for ProcessorUse {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            cpu: self.cpu + other.cpu,
            idle: self.idle + other.idle,
        }
    }
}

impl Sum for ProcessorUse {
    fn sum<I: Iterator<Item = Self>>(uses: I) -> Self {
        uses.fold(Self::default(), Self::add)
    }
}

pub fn milliseconds(count: f64) -> Duration {
    Duration::from_secs_f64(count.max(0.0) / 1000.0)
}
