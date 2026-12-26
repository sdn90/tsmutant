use std::collections::BTreeMap;
use std::path::Path;

use crate::differential::run_report::{RunMutant, Verdict};
use crate::oracle::report::{
    MutantEvidence, MutantReport, RequestedTests, TestRunOutcome, TestRunReport,
};

#[derive(Debug, PartialEq, Eq)]
pub enum Check {
    Settled(Finding),
    NeedsCoveringTests(RequestedTests),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Finding {
    AllFilesPass,
    SurvivorFails,
    SomeFileFails,
    CoveringTestsFail,
    CoveringTestsFailWithoutMutant,
    DetectedPasses,
    NoClaim,
    NotComparable,
}

impl Finding {
    pub fn is_difference(self) -> bool {
        match self {
            Self::SurvivorFails | Self::CoveringTestsFailWithoutMutant | Self::DetectedPasses => {
                true
            }
            Self::AllFilesPass
            | Self::SomeFileFails
            | Self::CoveringTestsFail
            | Self::NoClaim
            | Self::NotComparable => false,
        }
    }
}

pub fn check_whole_files(run: &RunMutant, oracle: &MutantReport) -> Check {
    let MutantEvidence::Runs(runs) = &oracle.evidence else {
        return Check::Settled(Finding::NotComparable);
    };
    let all_pass = runs.iter().all(|run| run.outcome == TestRunOutcome::Pass);
    let finding = match (&run.verdict, all_pass) {
        (Verdict::NotChecked, _) => Finding::NoClaim,
        (Verdict::Undecided, _) => Finding::NotComparable,
        (Verdict::Survived | Verdict::NoCoverage, true) => Finding::AllFilesPass,
        (Verdict::Survived | Verdict::NoCoverage, false) => Finding::SurvivorFails,
        (Verdict::Killed(_) | Verdict::Timeout(_), false) => Finding::SomeFileFails,
        (Verdict::Killed(witness) | Verdict::Timeout(witness), true) => {
            return Check::NeedsCoveringTests(RequestedTests {
                mutant: oracle.mutant.id,
                test_file: (&witness.test_file).into(),
                tests: witness.covering_tests.iter().cloned().collect(),
            });
        }
    };
    Check::Settled(finding)
}

pub fn check_covering_tests(run: &TestRunReport) -> Finding {
    let without_mutant = run.named_tests.as_ref().map(|named| &named.without_mutant);
    match (&run.outcome, without_mutant) {
        (TestRunOutcome::Pass, _) => Finding::DetectedPasses,
        (_, Some(TestRunOutcome::Pass)) => Finding::CoveringTestsFail,
        (_, _) => Finding::CoveringTestsFailWithoutMutant,
    }
}

pub fn is_same_mutant(run: &RunMutant, oracle: &MutantReport, oracle_root: &Path) -> bool {
    let mutant = &oracle.mutant;
    mutant.module.path() == oracle_root.join(&run.file)
        && mutant.mutator == run.mutator
        && mutant.replacement == run.replacement
}

pub type Counts = BTreeMap<(&'static str, Finding), usize>;
