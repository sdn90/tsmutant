use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Deserialize;

use crate::modules::manifest::ModuleId;
use crate::modules::project::{DEPENDENCY_DIRECTORY, ProjectRoot};
use crate::oracle::error::OracleError;
use crate::oracle::interrupt::Interrupt;
use crate::oracle::process::run_until_silent;
use crate::oracle::vitest::outcome::{EndedProcess, JsonReport, ProcessEnd};
use crate::oracle::vitest::progress::Progress;
use crate::oracle::workspace::Workspace;

pub mod outcome;
pub mod progress;

const PACKAGE: &str = "vitest/package.json";
const ENTRY: &str = "vitest/vitest.mjs";
const REPORT: &str = "report.json";
const PROGRESS: &str = "progress.jsonl";
const PROGRESS_REPORTER: &str = "progress_reporter.mjs";
const PROGRESS_REPORTER_TEXT: &str = include_str!("vitest/progress_reporter.mjs");
const ERRORS: &str = "errors.txt";
const NODE: &str = "node";
const ERROR_TEXT_CHARACTERS: usize = 2000;

pub struct Vitest {
    pub version: String,
    limit: Duration,
    workers: NonZeroUsize,
    interrupt: Interrupt,
}

#[derive(Deserialize)]
struct Package {
    version: String,
}

#[derive(Deserialize)]
struct ListedFile {
    file: PathBuf,
}

impl Vitest {
    pub fn of(
        root: &ProjectRoot,
        limit: Duration,
        workers: NonZeroUsize,
        interrupt: Interrupt,
    ) -> Result<Self, OracleError> {
        let path = root.path().join(DEPENDENCY_DIRECTORY).join(PACKAGE);
        let text = fs::read(&path).map_err(|error| OracleError::file(&path, error))?;
        let package: Package =
            serde_json::from_slice(&text).map_err(|error| OracleError::json(&path, error))?;
        Ok(Self {
            version: package.version,
            limit,
            workers,
            interrupt,
        })
    }

    pub fn test_files(&self, workspace: &Workspace<'_>) -> Result<Vec<PathBuf>, OracleError> {
        let list = workspace.scratch_directory().join(REPORT);
        let arguments = [
            "list".into(),
            "--filesOnly".into(),
            format!("--json={}", list.display()),
        ];
        let finished = self.execute(workspace, &arguments)?;
        if finished != ProcessEnd::Succeeded {
            return Err(OracleError::TestFileList(error_text(workspace)));
        }
        let text = fs::read(&list).map_err(|error| OracleError::file(&list, error))?;
        let listed: Vec<ListedFile> =
            serde_json::from_slice(&text).map_err(|error| OracleError::json(&list, error))?;
        Ok(listed.into_iter().map(|listed| listed.file).collect())
    }

    pub fn run(
        &self,
        workspace: &Workspace<'_>,
        test_files: &BTreeSet<ModuleId>,
        names: Option<&BTreeSet<String>>,
    ) -> Result<EndedProcess, OracleError> {
        let scratch = workspace.scratch_directory();
        let report = scratch.join(REPORT);
        let reporter = scratch.join(PROGRESS_REPORTER);
        fs::write(&reporter, PROGRESS_REPORTER_TEXT)
            .map_err(|error| OracleError::file(&reporter, error))?;
        let mut arguments = vec!["run".into()];
        arguments.extend(
            test_files
                .iter()
                .map(|file| workspace.path_of(file).display().to_string()),
        );
        arguments.extend([
            "--reporter=json".into(),
            format!("--reporter={}", reporter.display()),
            format!("--outputFile={}", report.display()),
            format!("--maxWorkers={}", self.workers),
        ]);
        if let Some(names) = names {
            arguments.push(format!("--testNamePattern={}", exact_name_pattern(names)));
        }
        let end = self.execute(workspace, &arguments)?;
        Ok(EndedProcess {
            end,
            report: read_report(&report)?.unwrap_or_default(),
            progress: Progress::read(&scratch.join(PROGRESS))?,
            error_text: error_text(workspace),
        })
    }

    fn execute(
        &self,
        workspace: &Workspace<'_>,
        arguments: &[String],
    ) -> Result<ProcessEnd, OracleError> {
        let progress = workspace.scratch_directory().join(PROGRESS);
        for left_by_last_run in [&workspace.scratch_directory().join(REPORT), &progress] {
            let _ = fs::remove_file(left_by_last_run);
        }
        let errors = workspace.scratch_directory().join(ERRORS);
        let errors = File::create(&errors).map_err(|error| OracleError::file(&errors, error))?;
        let mut command = Command::new(NODE);
        command
            .arg(workspace.root().join(DEPENDENCY_DIRECTORY).join(ENTRY))
            .args(arguments)
            .current_dir(workspace.root())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(errors);
        let progress_bytes = || fs::metadata(&progress).map_or(0, |file| file.len());
        let status = run_until_silent(
            self.limit,
            progress_bytes,
            &self.interrupt,
            NODE,
            &mut command,
        )?;
        Ok(match status {
            None => ProcessEnd::Silent,
            Some(status) if status.success() => ProcessEnd::Succeeded,
            Some(_) => ProcessEnd::Failed,
        })
    }
}

fn read_report(path: &Path) -> Result<Option<JsonReport>, OracleError> {
    let text = match fs::read(path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(OracleError::file(path, error)),
    };
    match serde_json::from_slice(&text) {
        Ok(report) => Ok(Some(report)),
        Err(error) if error.is_eof() => Ok(None),
        Err(error) => Err(OracleError::json(path, error)),
    }
}

pub fn exact_name_pattern(names: &BTreeSet<String>) -> String {
    let escaped: Vec<_> = names.iter().map(|name| escape(name)).collect();
    format!("^(?:{})$", escaped.join("|"))
}

fn escape(name: &str) -> String {
    let mut escaped = String::with_capacity(name.len());
    for character in name.chars() {
        if r"\^$.*+?()[]{}|/".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

fn error_text(workspace: &Workspace<'_>) -> String {
    let errors = fs::read(workspace.scratch_directory().join(ERRORS)).unwrap_or_default();
    let text = String::from_utf8_lossy(&errors);
    text.trim().chars().take(ERROR_TEXT_CHARACTERS).collect()
}
