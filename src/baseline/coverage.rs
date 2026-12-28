use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use crate::baseline::file::MeasuredFile;
use crate::baseline::imports::MutantsInImports;
use crate::baseline::run::CompletedRun;
use crate::mutants::id::MutantId;
use crate::suite::file::{TestFileId, TestName};
use crate::verdict::{Coverage, CoveringSet, IncompleteFiles, NeededFiles};

#[derive(Default)]
struct ReachInFile {
    tests: BTreeSet<TestName>,
    is_reached_outside_tests: bool,
    differs: bool,
}

#[derive(Default)]
struct ReachInAllFiles {
    is_reached: bool,
    needed: BTreeMap<TestFileId, CoveringSet>,
}

pub fn load_observed_mutants(
    measured: &BTreeMap<TestFileId, MeasuredFile>,
) -> BTreeMap<MutantId, BTreeSet<TestFileId>> {
    let mut observed: BTreeMap<MutantId, BTreeSet<TestFileId>> = BTreeMap::new();
    for (&file, measurement) in measured {
        if let MeasuredFile::Repeatable(run) = measurement {
            for &mutant in &run.outside_tests.differing {
                observed.entry(MutantId(mutant)).or_default().insert(file);
            }
        }
    }
    observed
}

const MIN_COSTLY_STEPS: u64 = 1_000;

pub fn collapse_costly_subsets(
    coverage: &mut BTreeMap<MutantId, Coverage>,
    measured: &BTreeMap<TestFileId, MeasuredFile>,
) {
    for entry in coverage.values_mut() {
        if let Coverage::Needed(needed) = entry {
            let updated = needed
                .iter()
                .map(|(file, covering)| {
                    let next = match (covering, measured.get(&file)) {
                        (CoveringSet::Subset(tests), Some(MeasuredFile::Repeatable(run)))
                            if subset_is_almost_whole(run, tests) =>
                        {
                            CoveringSet::Whole
                        }
                        _ => covering.clone(),
                    };
                    (file, next)
                })
                .collect();
            if let Some(files) = NeededFiles::new(updated) {
                *needed = files;
            }
        }
    }
}

fn subset_is_almost_whole(run: &CompletedRun, tests: &[TestName]) -> bool {
    let whole = run.cost().steps;
    let subset = run.cost_of(tests).steps;
    whole >= MIN_COSTLY_STEPS && subset.saturating_mul(2) >= whole
}

pub fn apply_reaching_only(coverage: &mut BTreeMap<MutantId, Coverage>) {
    for entry in coverage.values_mut() {
        if let Coverage::Needed(needed) = entry {
            let updated = needed
                .iter()
                .map(|(file, covering)| {
                    let next = match covering {
                        CoveringSet::Subset(tests) => CoveringSet::ReachingOnly(tests.clone()),
                        other => other.clone(),
                    };
                    (file, next)
                })
                .collect();
            if let Some(files) = NeededFiles::new(updated) {
                *needed = files;
            }
        }
    }
}

pub fn coverage_by_mutant(
    mutants: impl IntoIterator<Item = MutantId>,
    imports: &MutantsInImports,
    measured: &BTreeMap<TestFileId, MeasuredFile>,
) -> BTreeMap<MutantId, Coverage> {
    let mut reaches: BTreeMap<MutantId, ReachInAllFiles> = BTreeMap::new();
    for (&file, measurement) in measured {
        match measurement {
            MeasuredFile::Repeatable(run) => {
                let mut reaches_in_file = reach_in_file(run);
                if !run.unrepeatable_tests.is_empty() {
                    for mutant in imported_mutants(imports, file) {
                        let reach = reaches_in_file.entry(mutant).or_default();
                        reach.differs = true;
                        reach.tests.extend(run.unrepeatable_tests.iter().cloned());
                    }
                }
                for (mutant, reach) in reaches_in_file {
                    let total = reaches.entry(mutant).or_default();
                    total.is_reached = true;
                    if reach.differs {
                        total.needed.insert(file, reach.covering_set(run));
                    }
                }
            }
            MeasuredFile::Unrepeatable { .. } => {
                for mutant in imported_mutants(imports, file) {
                    let total = reaches.entry(mutant).or_default();
                    total.needed.insert(file, CoveringSet::Whole);
                }
            }
        }
    }
    mutants
        .into_iter()
        .map(|mutant| {
            let reach = reaches.remove(&mutant).unwrap_or_default();
            (mutant, reach.coverage())
        })
        .collect()
}

pub fn incomplete_files_by_mutant(
    imports: &MutantsInImports,
    incomplete: impl IntoIterator<Item = TestFileId>,
) -> BTreeMap<MutantId, IncompleteFiles> {
    let mut files: BTreeMap<MutantId, BTreeSet<TestFileId>> = BTreeMap::new();
    for file in incomplete {
        for mutant in imported_mutants(imports, file) {
            files.entry(mutant).or_default().insert(file);
        }
    }
    files
        .into_iter()
        .filter_map(|(mutant, files)| Some((mutant, IncompleteFiles::new(files)?)))
        .collect()
}

fn reach_in_file(run: &CompletedRun) -> BTreeMap<MutantId, ReachInFile> {
    let mut reaches: BTreeMap<MutantId, ReachInFile> = BTreeMap::new();
    for (name, test) in &run.tests {
        for &mutant in &test.reach.reached {
            let reach = reaches.entry(MutantId(mutant)).or_default();
            reach.tests.insert(name.clone());
        }
        for &mutant in &test.reach.deferred {
            reaches.entry(MutantId(mutant)).or_default();
        }
    }
    for &mutant in &run.outside_tests.reached {
        let reach = reaches.entry(MutantId(mutant)).or_default();
        reach.is_reached_outside_tests = true;
    }
    for &mutant in &run.outside_tests.deferred {
        reaches.entry(MutantId(mutant)).or_default();
    }
    let differing: BTreeSet<NonZeroU32> = run
        .tests
        .values()
        .map(|test| &test.reach)
        .chain([&run.outside_tests])
        .flat_map(|reach| reach.differing.iter().copied())
        .collect();
    for mutant in differing {
        reaches.entry(MutantId(mutant)).or_default().differs = true;
    }
    reaches
}

fn imported_mutants(
    imports: &MutantsInImports,
    file: TestFileId,
) -> impl Iterator<Item = MutantId> {
    imports
        .get(&file)
        .into_iter()
        .flatten()
        .flat_map(|range| {
            (0..range.count.get()).filter_map(|offset| range.first.checked_add(offset))
        })
        .map(MutantId)
}

impl ReachInFile {
    fn covering_set(self, run: &CompletedRun) -> CoveringSet {
        if self.is_reached_outside_tests || self.tests.len() == run.tests.len() {
            CoveringSet::Whole
        } else {
            CoveringSet::Subset(self.tests.into_iter().collect())
        }
    }
}

impl ReachInAllFiles {
    fn coverage(self) -> Coverage {
        match NeededFiles::new(self.needed) {
            Some(files) => Coverage::Needed(files),
            None if self.is_reached => Coverage::NeverDiffers,
            None => Coverage::NotReached,
        }
    }
}
