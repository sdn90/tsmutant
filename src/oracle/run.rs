use std::path::Path;
use std::time::{Duration, Instant};

use globset::Glob;

use crate::modules::closure::test_file_closures;
use crate::modules::discovery::find_source_files;
use crate::modules::manifest::ModuleId;
use crate::modules::numbering::list_mutants;
use crate::modules::project::ProjectRoot;
use crate::oracle::baseline::{NamedTestsBaseline, check_baseline, missing_names};
use crate::oracle::batch::run_batch;
use crate::oracle::error::OracleError;
use crate::oracle::interrupt::Interrupt;
use crate::oracle::journal::OracleJournal;
use crate::oracle::plan::{MutantPlan, TestBatch, plan_mutants};
use crate::oracle::pool::map_in_parallel;
use crate::oracle::provenance::{checkout_of, node_version};
use crate::oracle::report::{
    MutantEvidence, MutantReport, NamedTests, OracleReport, OracleRun, TestRunReport,
};
use crate::oracle::request::OracleRequest;
use crate::oracle::text::{MutatedModules, Unparsable};
use crate::oracle::vitest::Vitest;
use crate::oracle::workspace::{ModuleTexts, Workspace};

pub fn run_oracle(
    root: &ProjectRoot,
    request: &OracleRequest,
    interrupt: &Interrupt,
    out: Option<&Path>,
) -> Result<OracleReport, OracleError> {
    let checkout = checkout_of(root.path());
    let vitest = Vitest::of(root, request.limit, request.workers(), interrupt.clone())?;
    let mut first_workspace = Workspace::create(root)?;
    let mut files = find_source_files(root, &request.mutate, None)?;
    files.tests = first_workspace.with_texts(&ModuleTexts::new(), |workspace| {
        let listed = vitest.test_files(workspace)?;
        Ok(listed
            .iter()
            .filter_map(|file| workspace.original_path(file))
            .filter(|file| root.owns(file))
            .filter_map(|file| ModuleId::from_path(&file))
            .collect())
    })?;
    let closures = test_file_closures(root, &files)?;
    let mutants = list_mutants(&files)?;
    let modules = MutatedModules::read(&files, &mutants)?;
    let plans = plan_mutants(root, &request.selection, mutants, &closures)?;

    let mut workspaces = vec![first_workspace];
    while workspaces.len() < request.jobs.get() {
        workspaces.push(Workspace::create(root)?);
    }
    let baseline_started = Instant::now();
    let baseline = check_baseline(&mut workspaces, &vitest, &modules, &plans, interrupt)?;
    let run = OracleRun {
        root: root.path().into(),
        checkout,
        vitest_version: vitest.version.clone(),
        node_version: node_version()?,
        mutate: request.mutate.iter().map(Glob::to_string).collect(),
        jobs: request.jobs.get(),
        limit_seconds: request.limit.as_secs(),
        baseline_ms: milliseconds(baseline_started.elapsed()),
        test_files_with_unsupported_imports: closures
            .into_iter()
            .filter(|(_, closure)| closure.has_unsupported_import)
            .map(|(test_file, _)| test_file)
            .collect(),
    };
    let journal = out
        .map(|path| OracleJournal::create(path, &run))
        .transpose()?;
    let mutants = map_in_parallel(&mut workspaces, &plans, interrupt, |workspace, plan| {
        let mutant = test_mutant(workspace, &vitest, &modules, &baseline, plan)?;
        if let Some(journal) = &journal {
            journal.add(&mutant)?;
        }
        Ok(mutant)
    })?;
    Ok(OracleReport { run, mutants })
}

fn test_mutant(
    workspace: &mut Workspace<'_>,
    vitest: &Vitest,
    modules: &MutatedModules,
    baseline: &NamedTestsBaseline,
    plan: &MutantPlan,
) -> Result<MutantReport, OracleError> {
    let started = Instant::now();
    let mutant = plan.mutant.clone();
    let evidence = match modules.mutant_text(&mutant) {
        Err(Unparsable(reason)) => MutantEvidence::Unparsable(reason),
        Ok(text) => {
            let texts = ModuleTexts::from([(mutant.module.clone(), text)]);
            let mut runs = vec![];
            for batch in &plan.batches {
                let finished = run_batch(workspace, vitest, &texts, batch)?;
                runs.extend(finished.into_iter().map(|(test_file, result)| {
                    let named_tests = named_tests_of(batch, &result.executed, baseline);
                    TestRunReport {
                        test_file,
                        named_tests,
                        outcome: result.outcome,
                    }
                }));
            }
            MutantEvidence::Runs(runs)
        }
    };
    Ok(MutantReport {
        mutant,
        wall_ms: milliseconds(started.elapsed()),
        evidence,
    })
}

fn named_tests_of(
    batch: &TestBatch,
    executed: &[String],
    baseline: &NamedTestsBaseline,
) -> Option<NamedTests> {
    let TestBatch::NamedTests { names, .. } = batch else {
        return None;
    };
    Some(NamedTests {
        requested: names.iter().cloned().collect(),
        shared: names
            .iter()
            .filter(|name| executed.iter().filter(|other| other == name).count() > 1)
            .cloned()
            .collect(),
        missing: missing_names(names, executed),
        without_mutant: baseline.outcome_of(batch),
    })
}

fn milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).expect("a run is shorter than 2^64 ms")
}
