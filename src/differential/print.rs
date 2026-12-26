use std::fmt::{self, Display, Formatter};
use std::path::{Path, PathBuf};

use crate::differential::check::{Counts, Finding};
use crate::differential::run_report::{RunMutant, RunReport, Verdict};
use crate::oracle::report::{Failure, MutantReport, TestRunOutcome, TestRunReport};

pub struct Comparison {
    pub run: RunReport,
    pub oracle_root: PathBuf,
    pub counts: Counts,
    pub differences: Vec<Difference>,
}

pub struct Difference {
    pub finding: Finding,
    pub oracle: MutantReport,
    pub oracle_runs: Vec<TestRunReport>,
}

impl Verdict {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Survived => "Survived",
            Self::NoCoverage => "NoCoverage",
            Self::Killed(_) => "Killed",
            Self::Timeout(_) => "Timeout",
            Self::NotChecked => "NotChecked",
            Self::Undecided => "Undecided",
        }
    }
}

impl Display for Finding {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::AllFilesPass => "G1 holds: each test file passes",
            Self::SurvivorFails => "G1 DIFFERENCE: a test file fails",
            Self::SomeFileFails => "G2 holds: a test file fails",
            Self::CoveringTestsFail => "G2 holds: only the covering tests alone fail",
            Self::CoveringTestsFailWithoutMutant => {
                "G2 DIFFERENCE: the covering tests alone fail also without the mutant"
            }
            Self::DetectedPasses => "G2 DIFFERENCE: all tests pass",
            Self::NoClaim => {
                "no claim: a test file that is excluded or has known failing tests can reach the mutant"
            },
            Self::NotComparable => "not comparable",
        })
    }
}

impl Display for Comparison {
    fn fmt(&self, out: &mut Formatter<'_>) -> fmt::Result {
        for difference in &self.differences {
            let mutant = &self.run.mutants[&difference.oracle.mutant.id];
            self.fmt_difference(out, mutant, difference)?;
        }
        for ((status, finding), count) in &self.counts {
            writeln!(out, "{count:>6}  {status:<11}{finding}")?;
        }
        Ok(())
    }
}

impl Comparison {
    fn fmt_difference(
        &self,
        out: &mut Formatter<'_>,
        mutant: &RunMutant,
        difference: &Difference,
    ) -> fmt::Result {
        let RunMutant {
            file,
            line,
            mutator,
            replacement,
            reason,
            verdict,
            ..
        } = mutant;
        writeln!(out, "{}", difference.finding)?;
        writeln!(
            out,
            "  mutant {} {file}:{line} {mutator} {replacement:?}",
            difference.oracle.mutant.id
        )?;
        write!(out, "  run: {}", verdict.status())?;
        if let Verdict::Killed(witness) | Verdict::Timeout(witness) = verdict {
            write!(out, " in {}", witness.test_file)?;
        }
        writeln!(out, ", {reason:?}")?;
        for run in &difference.oracle_runs {
            let test_file = self.path_in_project(run.test_file.path());
            write!(out, "  oracle: {test_file}: {}", described(&run.outcome))?;
            if let Some(reason) = self.run.excluded_test_files.get(&test_file) {
                write!(out, " [excluded from the run: {reason}]")?;
            } else if !mutant.covering.contains_key(&test_file) {
                write!(out, " [not needed in the run]")?;
            }
            writeln!(out)?;
            if let Some(named) = &run.named_tests {
                writeln!(out, "    tests: {:?}", named.requested)?;
                writeln!(
                    out,
                    "    without mutant: {}",
                    described(&named.without_mutant)
                )?;
            }
        }
        writeln!(out)
    }

    fn path_in_project(&self, path: &Path) -> String {
        let inside = path.strip_prefix(&self.oracle_root).unwrap_or(path);
        inside.display().to_string()
    }
}

fn described(outcome: &TestRunOutcome) -> String {
    match outcome {
        TestRunOutcome::Pass => "pass".into(),
        TestRunOutcome::NoResult => "no result".into(),
        TestRunOutcome::Fail(Failure::Tests { failed_tests }) => format!("fail {failed_tests:?}"),
        TestRunOutcome::Fail(Failure::FileNotLoaded { message }) => {
            format!("the file does not load: {message:?}")
        }
        TestRunOutcome::Fail(Failure::OutsideTests { message }) => {
            format!("fails outside tests: {message:?}")
        }
    }
}
