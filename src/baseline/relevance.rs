use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::path::Path;

use crate::baseline::file::MeasuredFile;
use crate::baseline::routes::StockFiles;
use crate::modules::manifest::{Manifest, ModuleId, MutantRange};
use crate::mutants::id::MutantId;
use crate::suite::file::TestFileId;

const PARTS_OF_A_WHOLE: usize = 1_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Relevance {
    shared_name_words: usize,
    reach_in_source: usize,
}

#[derive(Debug, Default)]
pub struct RelevanceOfStockFiles {
    sources: BTreeMap<NonZeroU32, Source>,
    test_files: BTreeMap<TestFileId, StockTestFile>,
}

#[derive(Debug)]
struct Source {
    name: BTreeSet<String>,
    mutants: MutantRange,
}

#[derive(Debug)]
struct StockTestFile {
    name: BTreeSet<String>,
    reached: BTreeSet<NonZeroU32>,
}

impl RelevanceOfStockFiles {
    pub fn new(
        manifest: &Manifest,
        measured: &BTreeMap<TestFileId, MeasuredFile>,
        stock: &StockFiles,
    ) -> Self {
        if stock.is_empty() {
            return Self::default();
        }
        let sources = manifest.modules.iter().filter_map(|module| {
            let mutants = module.mutants?;
            let name = words_of_name(&module.id);
            Some((mutants.first, Source { name, mutants }))
        });
        let test_files = manifest.test_files.iter().filter_map(|file| {
            let id = TestFileId(file.id);
            let measured = measured.get(&id).filter(|_| stock.has(id))?;
            let reached = match measured {
                MeasuredFile::Repeatable(run) => run.reached(),
                MeasuredFile::Unrepeatable { .. } => BTreeSet::new(),
            };
            let name = words_of_name(&file.module);
            Some((id, StockTestFile { name, reached }))
        });
        Self {
            sources: sources.collect(),
            test_files: test_files.collect(),
        }
    }

    pub fn of(&self, file: TestFileId, MutantId(mutant): MutantId) -> Relevance {
        let source = self.sources.range(..=mutant).next_back();
        let (Some((_, source)), Some(test_file)) = (source, self.test_files.get(&file)) else {
            return Relevance::default();
        };
        let MutantRange { first, count } = source.mutants;
        let after = first.saturating_add(count.get());
        Relevance {
            shared_name_words: parts(
                source.name.intersection(&test_file.name).count(),
                source.name.union(&test_file.name).count(),
            ),
            reach_in_source: parts(
                test_file.reached.range(first..after).count(),
                test_file.reached.len(),
            ),
        }
    }
}

fn parts(count: usize, whole: usize) -> usize {
    (count * PARTS_OF_A_WHOLE).checked_div(whole).unwrap_or(0)
}

fn words_of_name(module: &ModuleId) -> BTreeSet<String> {
    let name = module.path().file_name().map(Path::new);
    let name = name.and_then(Path::to_str).unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    let mut words = BTreeSet::new();
    let mut word = String::new();
    let mut is_after_capital = false;
    for character in stem.chars() {
        let starts_word = character.is_uppercase() && !is_after_capital;
        if starts_word || !character.is_alphanumeric() {
            words.insert(std::mem::take(&mut word));
        }
        if character.is_alphanumeric() {
            word.extend(character.to_lowercase());
        }
        is_after_capital = character.is_uppercase();
    }
    words.insert(word);
    words.remove("");
    words
}
