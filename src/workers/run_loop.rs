use std::time::Duration;

use clap::ValueEnum;

const FAST_ANSWER_GRACE: Duration = Duration::from_secs(5);
const STOCK_ANSWER_GRACE: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RunLoop {
    Fast,
    Stock,
}

impl RunLoop {
    pub fn answer_grace(self) -> Duration {
        match self {
            Self::Fast => FAST_ANSWER_GRACE,
            Self::Stock => STOCK_ANSWER_GRACE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum LoopChoice {
    #[value(help = "The fast loop for each test file that it supports, and stock for the others")]
    Auto,
    #[value(help = "The run loop of tsmutant. It excludes the files that it does not support")]
    Fast,
    #[value(help = "Stock vitest, with the config, the plugins and the pool of the project")]
    Stock,
}
