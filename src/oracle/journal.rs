use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::oracle::error::OracleError;
use crate::oracle::report::{MutantReport, OracleReport, OracleRun};

pub struct OracleJournal {
    path: PathBuf,
    file: Mutex<File>,
}

impl OracleJournal {
    pub fn create(path: &Path, run: &OracleRun) -> Result<Self, OracleError> {
        let file = File::create(path).map_err(|error| OracleError::file(path, error))?;
        let journal = Self {
            path: path.into(),
            file: Mutex::new(file),
        };
        journal.write_line(run)?;
        Ok(journal)
    }

    pub fn add(&self, mutant: &MutantReport) -> Result<(), OracleError> {
        self.write_line(mutant)
    }

    fn write_line(&self, value: &impl Serialize) -> Result<(), OracleError> {
        let mut line = serde_json::to_vec(value).expect("a report has only text keys");
        line.push(b'\n');
        let mut file = self.file.lock().expect("an oracle worker does not panic");
        file.write_all(&line)
            .map_err(|error| OracleError::file(&self.path, error))
    }
}

impl OracleReport {
    pub fn read(path: &Path) -> Result<Self, OracleError> {
        let text = fs::read_to_string(path).map_err(|error| OracleError::file(path, error))?;
        let mut lines = text.lines();
        let run = parse_line(path, lines.next().unwrap_or_default())?;
        let mutants = lines
            .map(|line| parse_line(path, line))
            .collect::<Result<_, _>>()?;
        Ok(Self { run, mutants })
    }
}

fn parse_line<T: DeserializeOwned>(path: &Path, line: &str) -> Result<T, OracleError> {
    serde_json::from_str(line).map_err(|error| OracleError::json(path, error))
}
