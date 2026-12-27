use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::baseline::file::Baseline;
use crate::cache::closure_numbers::ClosureNumbers;
use crate::cache::key::{FileKeys, KeyInputs};
use crate::cache::outcomes::{FileOutcomes, RunOutcomes};
use crate::cache::record::{FileRecord, RecordedBaseline};
use crate::cache::refusal::Refusal;
use crate::cache::store::RecordStore;
use crate::modules::build::ProjectBuild;
use crate::modules::project::ProjectRoot;
use crate::suite::file::TestFileId;
use crate::workers::settings::StockLoads;

#[derive(Default)]
pub struct KnownResults {
    pub baseline: Baseline,
    pub outcomes: RunOutcomes,
}

pub struct ResultCache<'r> {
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
        let ranges = build
            .manifest
            .modules
            .iter()
            .filter_map(|module| Some((&module.id, module.mutants?)))
            .collect();
        let inputs = KeyInputs::new(project, settings, build, directory, outputs, files, stock);
        let keys = inputs.read();
        Self {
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
        let records: Vec<_> = self
            .keys
            .par_iter()
            .filter_map(|(&file, key)| {
                let test_file = &self.build.manifest.test_files[file.0 as usize].module;
                let record = self.store.read(test_file, *key.as_ref().ok()?)?;
                Some((file, record.into_results(&self.numbers[&file])?))
            })
            .collect();
        let mut known = KnownResults::default();
        for (file, (baseline, outcomes)) in records {
            baseline.add_to(&mut known.baseline, file);
            known.outcomes.insert_file(file, outcomes);
        }
        known
    }

    pub fn save<'b>(
        &self,
        baseline_with: impl Fn(TestFileId) -> &'b Baseline + Sync,
        known: &RunOutcomes,
        new: &RunOutcomes,
    ) -> io::Result<()> {
        let keys_now = self.inputs.read();
        self.keys
            .par_iter()
            .filter(|&(file, key)| keys_now.get(file) == Some(key))
            .filter(|(file, _)| known.of_file(**file).is_none() || new.of_file(**file).is_some())
            .try_for_each(|(&file, key)| {
                let (Ok(key), Some(recorded)) =
                    (key, RecordedBaseline::of(file, baseline_with(file)))
                else {
                    return Ok(());
                };
                let outcomes = match recorded {
                    RecordedBaseline::Unsupported(_) => FileOutcomes::default(),
                    RecordedBaseline::Repeatable(_) => [known, new]
                        .into_iter()
                        .filter_map(|outcomes| outcomes.of_file(file))
                        .fold(FileOutcomes::default(), |joined, newer| {
                            joined.joined_with(newer)
                        }),
                };
                let test_file = &self.build.manifest.test_files[file.0 as usize].module;
                match FileRecord::new(recorded, outcomes, &self.numbers[&file]) {
                    Some(record) => self.store.write(test_file, *key, &record),
                    None => Ok(()),
                }
            })
    }

    pub fn refusals(&self) -> impl Iterator<Item = (TestFileId, &Refusal)> {
        self.keys
            .iter()
            .filter_map(|(&file, key)| Some((file, key.as_ref().err()?)))
    }
}
