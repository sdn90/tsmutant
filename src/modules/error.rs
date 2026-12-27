use std::io;
use std::path::{Path, PathBuf};

use oxc::diagnostics::OxcDiagnostic;
use thiserror::Error;

use crate::modules::manifest::ModuleId;

#[derive(Debug, Error)]
pub enum BuildError {
    #[error("{}: {error}", path.display())]
    File { path: PathBuf, error: io::Error },
    #[error("{} is not a directory", .0.display())]
    NotADirectory(PathBuf),
    #[error("{} is not valid UTF-8", .0.display())]
    PathEncoding(PathBuf),
    #[error("no source file matches {0}")]
    NothingToMutate(String),
    #[error(
        "no source files found (tried src/** and modules imported by Vitest test files). Pass --mutate <glob> or set \"mutate\" in tsmutant.json"
    )]
    NothingToMutateAuto,
    #[error("{} is not empty and is not an tsmutant build directory", .0.display())]
    OutputOccupied(PathBuf),
    #[error("{}", .0.iter().map(ToString::to_string).collect::<Vec<_>>().join("\n"))]
    Modules(Vec<ModuleError>),
}

impl BuildError {
    pub fn file(path: &Path, error: io::Error) -> Self {
        Self::File {
            path: path.into(),
            error,
        }
    }
}

#[derive(Debug, Error)]
#[error("{module}: {reason}")]
pub struct ModuleError {
    module: ModuleId,
    reason: String,
}

impl ModuleError {
    pub fn new(module: &ModuleId, reason: impl ToString) -> Self {
        Self {
            module: module.clone(),
            reason: reason.to_string(),
        }
    }

    pub fn from_diagnostics(
        module: &ModuleId,
        text: &str,
        diagnostics: Vec<OxcDiagnostic>,
    ) -> Self {
        let rendered: Vec<_> = diagnostics
            .into_iter()
            .map(|diagnostic| diagnostic.render_with_source_code(text).to_string())
            .collect();
        Self::new(module, rendered.join("\n"))
    }
}

pub fn all_or_errors<T>(results: Vec<Result<T, ModuleError>>) -> Result<Vec<T>, BuildError> {
    let mut values = Vec::with_capacity(results.len());
    let mut errors = vec![];
    for result in results {
        match result {
            Ok(value) => values.push(value),
            Err(error) => errors.push(error),
        }
    }
    if errors.is_empty() {
        Ok(values)
    } else {
        Err(BuildError::Modules(errors))
    }
}
