use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

pub const LOWEST_NODE_VERSION: &str = "22.18";

#[derive(Debug, Error)]
pub enum WorkerError {
    #[error("{}: {error}", path.display())]
    File { path: PathBuf, error: io::Error },
    #[error("cannot start node: {0}. tsmutant needs Node {LOWEST_NODE_VERSION} or later")]
    Launch(io::Error),
    #[error("cannot open a connection for a worker: {0}")]
    Connection(io::Error),
    #[error(
        "cannot read the vitest config. tsmutant needs Node {LOWEST_NODE_VERSION} or later and vitest 4 or 5\n{0}"
    )]
    Settings(String),
    #[error("the vitest config has a define that the fast loop cannot replace: {0}")]
    Define(String),
    #[error("a worker did not get ready\n{0}")]
    NotReady(String),
    #[error("a worker sent a reply that is not in the protocol: {error}\n{line}")]
    Reply {
        line: String,
        error: serde_json::Error,
    },
    #[error("a worker answered another request than the one it got")]
    WrongReply,
}

impl WorkerError {
    pub fn file(path: &Path, error: io::Error) -> Self {
        Self::File {
            path: path.into(),
            error,
        }
    }
}
