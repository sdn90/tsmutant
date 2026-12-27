use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use crate::baseline::routes::RoutedBaseline;
use crate::modules::manifest::Manifest;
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
        Self {
            scope,
            manifest,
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
        let index = file.0 as usize;
        self.path_in_project(self.manifest.test_files[index].module.path())
    }

    pub fn path_in_project<'p>(&self, path: &'p Path) -> &'p str {
        path.strip_prefix(&self.manifest.root)
            .unwrap_or(path)
            .to_str()
            .expect("a module path is UTF-8")
    }
}

fn unusable(selections: &BTreeMap<CoveringSelection, Usability>) -> Vec<&CoveringSelection> {
    selections
        .iter()
        .filter(|(_, usability)| **usability == Usability::Unusable)
        .map(|(selection, _)| selection)
        .collect()
}
