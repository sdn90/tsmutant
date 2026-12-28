use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rayon::prelude::*;

use crate::baseline::file::Baseline;
use crate::cache::closure_numbers::ClosureNumbers;
use crate::cache::key::{FileKeys, KeyInputs, ProjectEntries};
use crate::cache::outcomes::{FileOutcomes, RunOutcomes};
use crate::cache::record::{FileRecord, RecordedBaseline};
use crate::cache::refusal::Refusal;
use crate::cache::store::RecordStore;
use crate::modules::build::ProjectBuild;
use crate::modules::manifest::TestFileRecord;
use crate::modules::project::ProjectRoot;
use crate::suite::file::TestFileId;
use crate::workers::settings::StockLoads;

#[derive(Default)]
pub struct KnownResults {
    pub baseline: Baseline,
    pub outcomes: RunOutcomes,
}

pub struct SavedResults {
    pub written: io::Result<()>,
    pub refusals: BTreeMap<TestFileId, Refusal>,
}

impl Default for SavedResults {
    fn default() -> Self {
        Self {
            written: Ok(()),
            refusals: BTreeMap::new(),
        }
    }
}

pub struct ResultCache<'r> {
    opened: SystemTime,
    build: &'r ProjectBuild,
    store: RecordStore<'r>,
    inputs: KeyInputs<'r>,
    keys: FileKeys,
    numbers: BTreeMap<TestFileId, ClosureNumbers>,
}

impl<'r> ResultCache<'r> {
    pub fn open(
        directory: &'r Path,
        project: &'r ProjectRoot,
        settings: &Path,
        build: &'r ProjectBuild,
        outputs: Vec<PathBuf>,
        files: BTreeSet<TestFileId>,
        stock: Option<StockLoads>,
    ) -> Self {
        let opened = SystemTime::now();
        let ranges = build
            .manifest
            .modules
            .iter()
            .filter_map(|module| Some((&module.id, module.mutants?)))
            .collect();
        let inputs = KeyInputs::new(project, settings, build, directory, outputs, files, stock);
        let keys = inputs.read();
        Self {
            opened,
            build,
            store: RecordStore::new(directory),
            numbers: keys
                .keys()
                .map(|&file| {
                    let closure = inputs.closure_with_setup_files(file);
                    (file, ClosureNumbers::new(&closure, &ranges))
                })
                .collect(),
            keys,
            inputs,
        }
    }

    pub fn load(&self) -> KnownResults {
        let project_entries = ProjectEntries::new();
        let records: Vec<_> = self
            .keys
            .par_iter()
            .filter_map(|(&file, key)| {
                let base_key = *key.as_ref().ok()?;
                let record = self.store.find(self.record_of(file), base_key, |record| {
                    let digest = self
                        .inputs
                        .observed_digest(&record.observed, &project_entries);
                    digest.ok()
                })?;
                Some((file, record.into_results(&self.numbers[&file])?))
            })
            .collect();
        let mut known = KnownResults::default();
        for (file, (baseline, outcomes)) in records {
            baseline.add_to(&mut known.baseline, file);
            known
                .baseline
                .observed
                .insert(file, outcomes.observed.clone());
            known.outcomes.insert_file(file, outcomes);
        }
        known
    }

    pub fn save<'b>(
        &self,
        baseline_with: impl Fn(TestFileId) -> &'b Baseline + Sync,
        known: &RunOutcomes,
        new: &RunOutcomes,
    ) -> SavedResults {
        let keys_now = self.inputs.read();
        let project_entries = ProjectEntries::new();
        let saved: Vec<_> = self
            .keys
            .par_iter()
            .filter(|(file, _)| known.of_file(**file).is_none() || new.of_file(**file).is_some())
            .filter_map(|(&file, key)| {
                let base_key = *key.as_ref().ok()?;
                let baseline = baseline_with(file);
                let recorded = RecordedBaseline::of(file, baseline)?;
                if keys_now.get(&file) != Some(key) {
                    return Some((file, Err(Refusal::ChangedDuringRun)));
                }
                let mut outcomes = match recorded {
                    RecordedBaseline::Unsupported(_) => FileOutcomes::default(),
                    RecordedBaseline::Repeatable(_) => [known, new]
                        .into_iter()
                        .filter_map(|outcomes| outcomes.of_file(file))
                        .fold(FileOutcomes::default(), |joined, newer| {
                            joined.joined_with(newer)
                        }),
                };
                outcomes.observed.merge(baseline.observed.get(&file)?);
                let observed = &outcomes.observed;
                let digest = match self.inputs.observed_digest(observed, &project_entries) {
                    Ok(digest) => digest,
                    Err(refusal) => return Some((file, Err(refusal))),
                };
                if self.inputs.has_changed_since(self.opened, observed) {
                    return Some((file, Err(Refusal::ChangedDuringRun)));
                }
                let record = FileRecord::new(recorded, outcomes, &self.numbers[&file])?;
                let written = self
                    .store
                    .write(self.record_of(file), base_key, digest, &record);
                Some((file, Ok(written)))
            })
            .collect();
        let mut results = SavedResults::default();
        for (file, result) in saved {
            match result {
                Ok(written) => results.written = results.written.and(written),
                Err(refusal) => {
                    results.refusals.insert(file, refusal);
                }
            }
        }
        results
    }

    fn record_of(&self, file: TestFileId) -> &'r TestFileRecord {
        &self.build.manifest.test_files[file.0 as usize]
    }

    pub fn refusals(&self) -> impl Iterator<Item = (TestFileId, &Refusal)> {
        self.keys
            .iter()
            .filter_map(|(&file, key)| Some((file, key.as_ref().err()?)))
    }
}
