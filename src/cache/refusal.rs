use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Error)]
pub enum Refusal {
    #[error("an import is unsupported or does not resolve")]
    UnsupportedImport,
    #[error("an import has a computed specifier")]
    ComputedImport,
    #[error("an import of {0} can read data outside the project modules")]
    BuiltinReachesOutside(String),
    #[error("the name {0} can read data outside the project modules")]
    NameReachesOutside(&'static str),
    #[error("{} is a package outside node_modules", .0.display())]
    LinkedPackage(PathBuf),
    #[error(
        "a directory with packages has no lockfile, so the versions of the packages are not known"
    )]
    NoLockfile,
    #[error("{0} can make Node load a file that is not in the key")]
    NodeLoadsFile(String),
    #[error("the setup file {} has no key: {reason}", file.display())]
    SetupFile { file: PathBuf, reason: Box<Refusal> },
    #[error("it is not a project module that tsmutant can read")]
    NotAProjectModule,
    #[error("vitest runs a global setup file, which can read data outside the project modules")]
    GlobalSetup,
    #[error("vitest loads a module that the static imports do not name")]
    ImportOutsideGraph,
    #[error("cannot read {}", .0.display())]
    Unreadable(PathBuf),
}

impl Refusal {
    pub fn unreadable(path: &Path) -> Self {
        Self::Unreadable(path.into())
    }
}
