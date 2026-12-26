use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::oracle::error::OracleError;

#[derive(Debug, Default)]
pub struct Progress {
    pub started: BTreeSet<PathBuf>,
    pub ended: BTreeSet<PathBuf>,
    pub unhandled: Vec<UnhandledError>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnhandledError {
    pub test_file: Option<PathBuf>,
    pub message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Event {
    Started(PathBuf),
    Ended(PathBuf),
    Unhandled(UnhandledError),
}

impl Progress {
    pub fn read(path: &Path) -> Result<Self, OracleError> {
        match fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|error| OracleError::json(path, error)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(OracleError::file(path, error)),
        }
    }

    pub fn parse(text: &str) -> Result<Self, serde_json::Error> {
        let complete_lines = text.rfind('\n').map_or("", |end| &text[..end]);
        let mut progress = Self::default();
        for line in complete_lines.lines() {
            match serde_json::from_str(line)? {
                Event::Started(file) => {
                    progress.started.insert(file);
                }
                Event::Ended(file) => {
                    progress.ended.insert(file);
                }
                Event::Unhandled(error) => progress.unhandled.push(error),
            }
        }
        Ok(progress)
    }

    pub fn is_running(&self, test_file: &Path) -> bool {
        self.started.contains(test_file) && !self.ended.contains(test_file)
    }
}
