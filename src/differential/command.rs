use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::differential::check::{
    Check, Counts, check_covering_tests, check_whole_files, is_same_mutant,
};
use crate::differential::error::DifferentialError;
use crate::differential::print::{Comparison, Difference};
use crate::differential::run_report::RunReport;
use crate::oracle::error::OracleError;
use crate::oracle::report::{
    MutantEvidence, MutantReport, OracleReport, RequestedTests, TestRunOutcome, TestRunReport,
};

pub fn compare_reports(
    root: &Path,
    run_path: &Path,
    oracle_paths: &[PathBuf],
    run_named_tests: impl FnOnce(Vec<RequestedTests>) -> Result<OracleReport, OracleError>,
) -> Result<Comparison, DifferentialError> {
    let run = read_run_report(run_path)?;
    let mut oracle_mutants = BTreeMap::new();
    for path in oracle_paths {
        let report = OracleReport::read(path)?;
        if report.run.root != root {
            return Err(DifferentialError::OtherProject {
                path: path.clone(),
                root: report.run.root,
            });
        }
        let mutants = report.mutants.into_iter();
        oracle_mutants.extend(mutants.map(|mutant| (mutant.mutant.id, mutant)));
    }

    let mut requests = vec![];
    let mut settled = vec![];
    let mut open = BTreeMap::new();
    for (id, oracle) in oracle_mutants {
        let mutant = run
            .mutants
            .get(&id)
            .filter(|mutant| is_same_mutant(mutant, &oracle, root))
            .ok_or(DifferentialError::OtherMutant(id))?;
        match check_whole_files(mutant, &oracle) {
            Check::Settled(finding) => {
                let runs = failed_runs(&oracle);
                settled.push((finding, oracle, runs));
            }
            Check::NeedsCoveringTests(request) => {
                requests.push(request);
                open.insert(id, oracle);
            }
        }
    }
    if !requests.is_empty() {
        for named in run_named_tests(requests)?.mutants {
            let oracle = open.remove(&named.mutant.id);
            let oracle = oracle.expect("the oracle reports only the requested mutants");
            let MutantEvidence::Runs(runs) = named.evidence else {
                unreachable!("the text of this mutant parsed in the first oracle run")
            };
            let covering = runs.first().expect("a request names one test file");
            settled.push((check_covering_tests(covering), oracle, runs));
        }
    }

    let mut counts = Counts::new();
    let mut differences = vec![];
    for (finding, oracle, oracle_runs) in settled {
        let status = run.mutants[&oracle.mutant.id].verdict.status();
        *counts.entry((status, finding)).or_default() += 1;
        if finding.is_difference() {
            differences.push(Difference {
                finding,
                oracle,
                oracle_runs,
            });
        }
    }
    Ok(Comparison {
        run,
        oracle_root: root.into(),
        counts,
        differences,
    })
}

fn read_run_report(path: &Path) -> Result<RunReport, DifferentialError> {
    let text = fs::read_to_string(path).map_err(|error| DifferentialError::File {
        path: path.into(),
        error,
    })?;
    RunReport::parse(&text).map_err(|error| DifferentialError::RunReport {
        path: path.into(),
        error,
    })
}

fn failed_runs(oracle: &MutantReport) -> Vec<TestRunReport> {
    match &oracle.evidence {
        MutantEvidence::Unparsable(_) => vec![],
        MutantEvidence::Runs(runs) => runs
            .iter()
            .filter(|run| run.outcome != TestRunOutcome::Pass)
            .cloned()
            .collect(),
    }
}
