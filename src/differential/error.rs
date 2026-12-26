use std::io;
use std::num::NonZeroU32;
use std::path::PathBuf;

use thiserror::Error;

use crate::oracle::error::OracleError;

#[derive(Debug, Error)]
pub enum DifferentialError {
    #[error(transparent)]
    Oracle(#[from] OracleError),
    #[error("{}: {error}", path.display())]
    File { path: PathBuf, error: io::Error },
    #[error("{}: {error}", path.display())]
    RunReport {
        path: PathBuf,
        error: serde_json::Error,
    },
    #[error("{} is a report of another project, {}", path.display(), root.display())]
    OtherProject { path: PathBuf, root: PathBuf },
    #[error("mutant {0} is not the same mutant in the two reports")]
    OtherMutant(NonZeroU32),
}
