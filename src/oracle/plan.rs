use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use crate::modules::closure::ImportClosure;
use crate::modules::manifest::{ModuleId, MutantRecord};
use crate::modules::project::ProjectRoot;
use crate::oracle::error::OracleError;
use crate::oracle::report::RequestedTests;
use crate::oracle::request::MutantSelection;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TestBatch {
    WholeFiles(BTreeSet<ModuleId>),
    NamedTests {
        test_file: ModuleId,
        names: BTreeSet<String>,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct MutantPlan {
    pub mutant: MutantRecord,
    pub batches: Vec<TestBatch>,
}

pub fn plan_mutants(
    root: &ProjectRoot,
    selection: &MutantSelection,
    mutants: Vec<MutantRecord>,
    closures: &BTreeMap<ModuleId, ImportClosure>,
) -> Result<Vec<MutantPlan>, OracleError> {
    let mut numbered: BTreeMap<_, _> = mutants.into_iter().map(|m| (m.id, m)).collect();
    let chosen = match selection {
        MutantSelection::All => numbered.keys().copied().collect(),
        MutantSelection::Numbers(numbers) => numbers.clone(),
        MutantSelection::Sample { size, seed } => {
            let numbers = numbered.keys().copied();
            let chosen = fastrand::Rng::with_seed(*seed).choose_multiple(numbers, *size);
            chosen.into_iter().collect()
        }
        MutantSelection::NamedTests(requests) => {
            return plan_named_tests(root, requests, &mut numbered, closures);
        }
    };
    chosen
        .into_iter()
        .map(|number| {
            let mutant = take_mutant(&mut numbered, number)?;
            let test_files: BTreeSet<_> = closures
                .iter()
                .filter(|(_, closure)| closure.modules.contains(&mutant.module))
                .map(|(test_file, _)| test_file.clone())
                .collect();
            let batches = if test_files.is_empty() {
                vec![]
            } else {
                vec![TestBatch::WholeFiles(test_files)]
            };
            Ok(MutantPlan { mutant, batches })
        })
        .collect()
}

fn plan_named_tests(
    root: &ProjectRoot,
    requests: &[RequestedTests],
    numbered: &mut BTreeMap<NonZeroU32, MutantRecord>,
    closures: &BTreeMap<ModuleId, ImportClosure>,
) -> Result<Vec<MutantPlan>, OracleError> {
    let mut batches: BTreeMap<NonZeroU32, Vec<TestBatch>> = BTreeMap::new();
    for request in requests {
        let path = root.path().join(&request.test_file);
        let test_file = ModuleId::from_path(&path).expect("a path from JSON is UTF-8");
        if !closures.contains_key(&test_file) {
            return Err(OracleError::UnknownTestFile {
                mutant: request.mutant,
                test_file,
            });
        }
        if request.tests.is_empty() {
            return Err(OracleError::NoTestNames(request.mutant));
        }
        let batch = TestBatch::NamedTests {
            test_file,
            names: request.tests.iter().cloned().collect(),
        };
        batches.entry(request.mutant).or_default().push(batch);
    }
    batches
        .into_iter()
        .map(|(number, batches)| {
            let mutant = take_mutant(numbered, number)?;
            Ok(MutantPlan { mutant, batches })
        })
        .collect()
}

fn take_mutant(
    numbered: &mut BTreeMap<NonZeroU32, MutantRecord>,
    number: NonZeroU32,
) -> Result<MutantRecord, OracleError> {
    numbered
        .remove(&number)
        .ok_or(OracleError::UnknownMutant(number))
}
