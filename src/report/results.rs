use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use crate::baseline::routes::RoutedBaseline;
use crate::modules::manifest::{Manifest, ModuleId, TestFileRecord};
use crate::mutants::id::MutantId;
use crate::schedule::mutants::FinishedMutants;
use crate::schedule::work::{ClosedMutant, SuspectFailures, Usability};
use crate::suite::file::TestFileId;
use crate::verdict::{Coverage, CoveringSelection, EvidenceStore, IncompleteFiles, Status, status};

#[derive(Clone, Copy, Debug, Default)]
pub struct PhaseTimes {
    pub settings: Duration,
    pub build: Duration,
    pub cache_read: Duration,
    pub baseline: Duration,
    pub mutants: Duration,
    pub cache_write: Duration,
}

pub struct MutantScope {
    pub changed_since: Option<String>,
    pub chosen: Option<BTreeSet<MutantId>>,
    pub mutants_in_all_lines: usize,
}

pub struct RunResults {
    pub scope: MutantScope,
    pub manifest: Manifest,
    pub test_file_labels: Vec<String>,
    pub baseline: RoutedBaseline,
    pub coverage: BTreeMap<MutantId, Coverage>,
    pub statuses: BTreeMap<MutantId, Status>,
    pub closed: BTreeMap<MutantId, ClosedMutant>,
    pub selections: BTreeMap<CoveringSelection, Usability>,
}

impl RunResults {
    pub fn new(
        scope: MutantScope,
        manifest: Manifest,
        baseline: RoutedBaseline,
        coverage: BTreeMap<MutantId, Coverage>,
        incomplete: &BTreeMap<MutantId, IncompleteFiles>,
        finished: FinishedMutants,
    ) -> Self {
        let mut store = EvidenceStore::default();
        let mut closed = BTreeMap::new();
        for mutant in finished.mutants {
            store.join(mutant.evidence.clone());
            closed.insert(mutant.mutant, mutant);
        }
        let selections = finished.selections;
        let unusable = unusable(&selections);
        let statuses = coverage
            .iter()
            .map(|(&mutant, coverage)| {
                let coverage = coverage.without(&unusable);
                let incomplete = incomplete.get(&mutant);
                (mutant, status(&store, mutant, &coverage, incomplete, false))
            })
            .collect();
        let test_file_labels = build_test_file_labels(&manifest.root, &manifest.test_files);
        Self {
            scope,
            manifest,
            test_file_labels,
            baseline,
            coverage,
            statuses,
            closed,
            selections,
        }
    }

    pub fn unusable_selections(&self) -> Vec<&CoveringSelection> {
        unusable(&self.selections)
    }

    pub fn suspect_failures(&self) -> SuspectFailures {
        self.closed
            .values()
            .map(|closed| closed.suspect_failures)
            .sum()
    }

    pub fn test_file_path(&self, file: TestFileId) -> &str {
        &self.test_file_labels[file.0 as usize]
    }

    pub fn path_in_project<'p>(&self, path: &'p Path) -> &'p str {
        path_in_project(&self.manifest.root, path)
    }
}

pub fn build_test_file_labels(root: &Path, test_files: &[TestFileRecord]) -> Vec<String> {
    let mut module_counts: BTreeMap<&ModuleId, usize> = BTreeMap::new();
    let mut pair_counts: BTreeMap<(&ModuleId, &str), usize> = BTreeMap::new();
    for record in test_files {
        *module_counts.entry(&record.module).or_default() += 1;
        if let Some(spec) = &record.spec {
            *pair_counts
                .entry((&record.module, spec.project.as_str()))
                .or_default() += 1;
        }
    }
    test_files
        .iter()
        .map(|record| {
            let rel = path_in_project(root, record.module.path());
            if module_counts[&record.module] == 1 {
                return rel.to_owned();
            }
            if let Some(spec) = &record.spec {
                if !spec.project.is_empty()
                    && pair_counts[&(&record.module, spec.project.as_str())] == 1
                {
                    format!("{rel} [{}]", spec.project)
                } else {
                    format!("{rel} [{}:{}:{}]", spec.project, spec.pool, spec.environment)
                }
            } else {
                format!("{rel} #{}", record.id)
            }
        })
        .collect()
}

fn path_in_project<'p>(root: &Path, path: &'p Path) -> &'p str {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_str()
        .expect("a module path is UTF-8")
}

fn unusable(selections: &BTreeMap<CoveringSelection, Usability>) -> Vec<&CoveringSelection> {
    selections
        .iter()
        .filter(|(_, usability)| **usability == Usability::Unusable)
        .map(|(selection, _)| selection)
        .collect()
}
