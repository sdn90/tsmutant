use std::io;
use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ChangesError {
    #[error("cannot start git: {0}")]
    Launch(io::Error),
    #[error("--diff needs a git repository, and {} is not in one", .0.display())]
    NoRepository(PathBuf),
    #[error("git does not know the revision {0}")]
    UnknownRevision(String),
    #[error("git cannot compare the project with {revision}: {errors}")]
    Git { revision: String, errors: String },
    #[error("cannot read the output of git diff: {0:?}")]
    Output(String),
}
