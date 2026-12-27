use std::fmt::{self, Display, Formatter};
use std::str::FromStr;

use serde::Serialize;
use thiserror::Error;

use crate::report::document::ReportedStatus;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusCounts {
    pub killed: usize,
    pub timeout: usize,
    pub survived: usize,
    pub no_coverage: usize,
    pub compile_error: usize,
    pub runtime_error: usize,
    pub ignored: usize,
    pub pending: usize,
}

impl FromIterator<ReportedStatus> for StatusCounts {
    fn from_iter<Statuses: IntoIterator<Item = ReportedStatus>>(statuses: Statuses) -> Self {
        let mut counts = Self::default();
        for status in statuses {
            *match status {
                ReportedStatus::Killed => &mut counts.killed,
                ReportedStatus::Timeout => &mut counts.timeout,
                ReportedStatus::Survived => &mut counts.survived,
                ReportedStatus::NoCoverage => &mut counts.no_coverage,
                ReportedStatus::CompileError => &mut counts.compile_error,
                ReportedStatus::RuntimeError => &mut counts.runtime_error,
                ReportedStatus::Ignored => &mut counts.ignored,
                ReportedStatus::Pending => &mut counts.pending,
            } += 1;
        }
        counts
    }
}

impl StatusCounts {
    pub fn score(&self) -> MutationScore {
        let detected = self.killed + self.timeout;
        MutationScore {
            detected,
            scored: detected + self.undetected(),
        }
    }

    pub fn undetected(&self) -> usize {
        self.survived + self.no_coverage
    }

    pub fn shown(&self) -> impl Iterator<Item = (ReportedStatus, usize)> {
        let scored = [
            (ReportedStatus::Killed, self.killed),
            (ReportedStatus::Timeout, self.timeout),
            (ReportedStatus::Survived, self.survived),
            (ReportedStatus::NoCoverage, self.no_coverage),
        ];
        let not_scored = [
            (ReportedStatus::CompileError, self.compile_error),
            (ReportedStatus::RuntimeError, self.runtime_error),
            (ReportedStatus::Ignored, self.ignored),
            (ReportedStatus::Pending, self.pending),
        ];
        scored
            .into_iter()
            .chain(not_scored.into_iter().filter(|(_, count)| *count > 0))
    }
}

impl Display for StatusCounts {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        write!(out, "mutation score {}", self.score())?;
        for (index, (status, count)) in self.shown().enumerate() {
            let separator = if index == 0 { ":" } else { "," };
            write!(out, "{separator} {count} {status:?}")?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MutationScore {
    detected: usize,
    scored: usize,
}

impl MutationScore {
    pub fn percent(self) -> f64 {
        if self.scored == 0 {
            100.0
        } else {
            self.detected as f64 * 100.0 / self.scored as f64
        }
    }
}

impl Display for MutationScore {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        let hundredths = (self.detected * 10_000)
            .checked_div(self.scored)
            .unwrap_or(10_000);
        write!(out, "{}.{:02}%", hundredths / 100, hundredths % 100)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Percent(f64);

impl Percent {
    pub fn new(value: f64) -> Result<Self, String> {
        if (0.0..=100.0).contains(&value) {
            Ok(Self(value))
        } else {
            Err("it is not a number from 0 to 100".into())
        }
    }
}

impl FromStr for Percent {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse()
            .map_err(|_| "it is not a number from 0 to 100".into())
            .and_then(Self::new)
    }
}

#[derive(Clone, Copy, Debug, Default, clap::Args)]
pub struct ScoreGate {
    #[arg(
        long,
        value_name = "PERCENT",
        help_heading = "Output",
        help = "Exit with code 2 if mutation score is below PERCENT (0-100)"
    )]
    pub min_score: Option<Percent>,
    #[arg(
        long,
        help_heading = "Output",
        help = "Exit with code 2 if any mutant survives or has no coverage"
    )]
    pub fail_on_survivors: bool,
}

#[derive(Debug, PartialEq, Eq, Error)]
#[error("{}", .0.join("; "))]
pub struct GateFailure(Vec<String>);

impl ScoreGate {
    pub fn check(&self, counts: &StatusCounts) -> Result<(), GateFailure> {
        let score = counts.score();
        let mut failures = vec![];
        if let Some(Percent(minimum)) = self.min_score
            && score.percent() < minimum
        {
            failures.push(format!(
                "the mutation score {score} is below the minimum of {minimum}%"
            ));
        }
        if self.fail_on_survivors && counts.undetected() > 0 {
            failures.push(format!(
                "no test detects {} mutants: {} survived, {} have no coverage",
                counts.undetected(),
                counts.survived,
                counts.no_coverage
            ));
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(GateFailure(failures))
        }
    }
}
