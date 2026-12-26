use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::modules::error::BuildError;
use crate::modules::manifest::ModuleId;

#[derive(Debug, Error)]
pub enum OracleError {
    #[error(transparent)]
    Project(#[from] BuildError),
    #[error("{}: {error}", path.display())]
    File { path: PathBuf, error: io::Error },
    #[error("{}: {error}", path.display())]
    Json {
        path: PathBuf,
        error: serde_json::Error,
    },
    #[error("cannot start {program}: {error}")]
    Program {
        program: &'static str,
        error: io::Error,
    },
    #[error("vitest cannot list the test files of the project:\n{0}")]
    TestFileList(String),
    #[error("the project has no mutant {0}")]
    UnknownMutant(NonZeroU32),
    #[error("mutant {mutant}: vitest does not run {test_file} in this project")]
    UnknownTestFile {
        mutant: NonZeroU32,
        test_file: ModuleId,
    },
    #[error("mutant {0}: the list of test names is empty")]
    NoTestNames(NonZeroU32),
    #[error("the baseline does not pass, so no mutant was run:\n{}", .0.join("\n"))]
    Baseline(Vec<String>),
    #[error("interrupted")]
    Interrupted,
}

impl OracleError {
    pub fn file(path: &Path, error: io::Error) -> Self {
        Self::File {
            path: path.into(),
            error,
        }
    }

    pub fn json(path: &Path, error: serde_json::Error) -> Self {
        Self::Json {
            path: path.into(),
            error,
        }
    }
}
