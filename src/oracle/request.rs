use std::collections::BTreeSet;
use std::fs;
use std::num::{NonZeroU32, NonZeroUsize};
use std::path::{Path, PathBuf};
use std::thread::available_parallelism;
use std::time::Duration;

use globset::Glob;

use crate::oracle::error::OracleError;
use crate::oracle::report::RequestedTests;

pub struct OracleRequest {
    pub mutate: Vec<Glob>,
    pub selection: MutantSelection,
    pub jobs: NonZeroUsize,
    pub limit: Duration,
}

impl OracleRequest {
    pub fn workers(&self) -> NonZeroUsize {
        let cores = available_parallelism().map_or(1, NonZeroUsize::get);
        NonZeroUsize::new(cores / self.jobs).unwrap_or(NonZeroUsize::MIN)
    }
}

pub enum MutantSelection {
    All,
    Numbers(BTreeSet<NonZeroU32>),
    Sample { size: usize, seed: u64 },
    NamedTests(Vec<RequestedTests>),
}

impl MutantSelection {
    pub fn read_named_tests(path: &PathBuf) -> Result<Self, OracleError> {
        let text = fs::read(path).map_err(|error| OracleError::file(path, error))?;
        parse_named_tests(path, &text).map(Self::NamedTests)
    }
}

fn parse_named_tests(path: &Path, text: &[u8]) -> Result<Vec<RequestedTests>, OracleError> {
    serde_json::from_slice(text).map_err(|error| OracleError::json(path, error))
}
