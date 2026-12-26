use std::collections::BTreeMap;

use crate::baseline::file::{Baseline, MeasuredFile};
use crate::baseline::run::{ExclusionReason, KnownFailures};
use crate::suite::file::{TestFileId, TestName};
use crate::workers::run_loop::RunLoop;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StockReason {
    Chosen,
    RefusedByFastLoop(String),
}

#[derive(Debug, Default)]
pub struct StockFiles(BTreeMap<TestFileId, StockReason>);

#[derive(Debug, PartialEq, Eq)]
pub enum FileRoute {
    Fast,
    Stock(StockReason),
    Excluded(ExclusionReason),
}

pub struct RoutedBaseline {
    pub measured: BTreeMap<TestFileId, MeasuredFile>,
    routes: BTreeMap<TestFileId, FileRoute>,
}

impl FromIterator<(TestFileId, StockReason)> for StockFiles {
    fn from_iter<Files: IntoIterator<Item = (TestFileId, StockReason)>>(files: Files) -> Self {
        Self(files.into_iter().collect())
    }
}

impl StockFiles {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, file: TestFileId) -> bool {
        self.0.contains_key(&file)
    }

    pub fn files(&self) -> impl Iterator<Item = TestFileId> {
        self.0.keys().copied()
    }

    pub fn run_loop_of(&self, file: TestFileId) -> RunLoop {
        if self.has(file) {
            RunLoop::Stock
        } else {
            RunLoop::Fast
        }
    }

    pub fn retain(&mut self, is_kept: impl Fn(TestFileId) -> bool) {
        self.0.retain(|&file, _| is_kept(file));
    }

    pub fn add_files_that_fast_loop_refused(&mut self, fast: &Baseline) {
        let excluded = fast.excluded.iter().map(|(&file, reason)| {
            let reason = match reason {
                ExclusionReason::Unsupported(feature) => feature.clone(),
                other => other.to_string(),
            };
            (file, reason)
        });
        let failing = fast
            .files_with_known_failures()
            .map(|(file, failures)| (file, describe_failures(failures)));
        self.0.extend(
            excluded
                .chain(failing)
                .map(|(file, reason)| (file, StockReason::RefusedByFastLoop(reason))),
        );
    }
}

fn describe_failures(failures: &KnownFailures) -> String {
    let tests: Vec<_> = failures.keys().map(TestName::as_str).collect();
    format!("tests fail without a mutant: \"{}\"", tests.join("\", \""))
}

impl RoutedBaseline {
    pub fn new(baseline: Baseline, stock: StockFiles) -> Self {
        let mut routes: BTreeMap<_, _> = baseline
            .measured
            .keys()
            .map(|&file| (file, FileRoute::Fast))
            .collect();
        for (file, reason) in stock.0 {
            routes.insert(file, FileRoute::Stock(reason));
        }
        for (file, reason) in baseline.excluded {
            routes.insert(file, FileRoute::Excluded(reason));
        }
        Self {
            measured: baseline.measured,
            routes,
        }
    }

    pub fn routes(&self) -> impl Iterator<Item = (TestFileId, &FileRoute)> {
        self.routes.iter().map(|(&file, route)| (file, route))
    }

    pub fn excluded(&self) -> impl Iterator<Item = (TestFileId, &ExclusionReason)> {
        self.routes().filter_map(|(file, route)| match route {
            FileRoute::Excluded(reason) => Some((file, reason)),
            FileRoute::Fast | FileRoute::Stock(_) => None,
        })
    }

    pub fn exclusion_of(&self, file: TestFileId) -> Option<&ExclusionReason> {
        match self.routes.get(&file)? {
            FileRoute::Excluded(reason) => Some(reason),
            FileRoute::Fast | FileRoute::Stock(_) => None,
        }
    }

    pub fn files_with_known_failures(&self) -> impl Iterator<Item = (TestFileId, &KnownFailures)> {
        files_with_known_failures(&self.measured)
    }

    pub fn has_incomplete_files(&self) -> bool {
        self.excluded().next().is_some() || self.files_with_known_failures().next().is_some()
    }
}

pub fn files_with_known_failures(
    measured: &BTreeMap<TestFileId, MeasuredFile>,
) -> impl Iterator<Item = (TestFileId, &KnownFailures)> {
    measured
        .iter()
        .map(|(&file, measured)| (file, measured.known_failures()))
        .filter(|(_, failures)| !failures.is_empty())
}
