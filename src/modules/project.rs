use std::fs;
use std::path::{Path, PathBuf};

use crate::modules::error::BuildError;

pub const DEPENDENCY_DIRECTORY: &str = "node_modules";

pub struct ProjectRoot(PathBuf);

impl ProjectRoot {
    pub fn open(directory: &Path) -> Result<Self, BuildError> {
        let root =
            fs::canonicalize(directory).map_err(|error| BuildError::file(directory, error))?;
        if !root.is_dir() {
            return Err(BuildError::NotADirectory(root));
        }
        if root.to_str().is_none() {
            return Err(BuildError::PathEncoding(root));
        }
        Ok(Self(root))
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn owns(&self, file: &Path) -> bool {
        file.strip_prefix(&self.0)
            .is_ok_and(|inside| !is_installed(inside))
    }
}

pub fn is_installed(file: &Path) -> bool {
    file.components()
        .any(|component| component.as_os_str() == DEPENDENCY_DIRECTORY)
}
