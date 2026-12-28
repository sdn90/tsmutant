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

const VITEST_DIRECTORY: &str = "vitest";
const VITE_PLUS_DIRECTORY: &str = "vite-plus";
const PACKAGE_FILE: &str = "package.json";
const ENTRY_FILE: &str = "vitest.mjs";
const PACKAGE: &str = "vitest/package.json";
const REPORT: &str = "report.json";
const PROGRESS: &str = "progress.jsonl";
const PROGRESS_REPORTER: &str = "progress_reporter.mjs";
const PROGRESS_REPORTER_TEXT: &str = include_str!("vitest/progress_reporter.mjs");
const ERRORS: &str = "errors.txt";
const NODE: &str = "node";
const ERROR_TEXT_CHARACTERS: usize = 2000;

pub struct Vitest {
    pub version: String,
    entry: PathBuf,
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
        let (path, entry) = resolve_vitest_files(root.path());
        let text = fs::read(&path).map_err(|error| OracleError::file(&path, error))?;
        let package: Package =
            serde_json::from_slice(&text).map_err(|error| OracleError::json(&path, error))?;
        Ok(Self {
            version: package.version,
            entry,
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
            .arg(workspace.root().join(&self.entry))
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

fn resolve_vitest_files(root: &Path) -> (PathBuf, PathBuf) {
    let direct = root.join(DEPENDENCY_DIRECTORY).join(VITEST_DIRECTORY);
    if has_vitest_files(&direct) {
        return vitest_files_in(root, &direct);
    }
    let vite_plus = root.join(DEPENDENCY_DIRECTORY).join(VITE_PLUS_DIRECTORY);
    if let Ok(canonical) = fs::canonicalize(&vite_plus)
        && let Some(found) = vitest_dir_near_vite_plus(&canonical)
    {
        return vitest_files_in(root, &found);
    }
    let missing_package = root.join(DEPENDENCY_DIRECTORY).join(PACKAGE);
    let missing_entry = Path::new(DEPENDENCY_DIRECTORY)
        .join(VITEST_DIRECTORY)
        .join(ENTRY_FILE);
    (missing_package, missing_entry)
}

fn vitest_dir_near_vite_plus(vite_plus: &Path) -> Option<PathBuf> {
    let sibling = vite_plus
        .parent()
        .map(|parent| parent.join(VITEST_DIRECTORY));
    let nested = Some(vite_plus.join(DEPENDENCY_DIRECTORY).join(VITEST_DIRECTORY));
    let ancestors = vite_plus
        .ancestors()
        .skip(1)
        .map(|ancestor| ancestor.join(DEPENDENCY_DIRECTORY).join(VITEST_DIRECTORY));
    sibling
        .into_iter()
        .chain(nested)
        .chain(ancestors)
        .find_map(|directory| {
            has_vitest_files(&directory).then(|| fs::canonicalize(&directory).unwrap_or(directory))
        })
}

fn has_vitest_files(directory: &Path) -> bool {
    directory.join(PACKAGE_FILE).is_file() && directory.join(ENTRY_FILE).is_file()
}

fn vitest_files_in(root: &Path, directory: &Path) -> (PathBuf, PathBuf) {
    let package = directory.join(PACKAGE_FILE);
    let entry_path = directory.join(ENTRY_FILE);
    let entry = entry_path
        .strip_prefix(root)
        .map_or_else(|_| entry_path.clone(), Path::to_path_buf);
    (package, entry)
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::Path;

    use tempfile::TempDir;

    use super::resolve_vitest_files;

    fn write_vitest(directory: &Path) {
        fs::create_dir_all(directory).unwrap();
        fs::write(directory.join("package.json"), r#"{"version":"5.1.0"}"#).unwrap();
        fs::write(directory.join("vitest.mjs"), "").unwrap();
    }

    #[test]
    fn resolves_vitest_via_pnpm_vite_plus_symlink() {
        let temp = TempDir::new().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let vite_plus = root.join("node_modules/.pnpm/vite-plus@1.0.0/node_modules/vite-plus");
        let vitest = root.join("node_modules/.pnpm/vitest@5.1.0/node_modules/vitest");
        fs::create_dir_all(&vite_plus).unwrap();
        write_vitest(&vitest);
        symlink(
            "../../vitest@5.1.0/node_modules/vitest",
            root.join("node_modules/.pnpm/vite-plus@1.0.0/node_modules/vitest"),
        )
        .unwrap();
        symlink(
            ".pnpm/vite-plus@1.0.0/node_modules/vite-plus",
            root.join("node_modules/vite-plus"),
        )
        .unwrap();

        let (package, entry) = resolve_vitest_files(&root);
        assert_eq!(package, vitest.join("package.json"));
        assert_eq!(
            entry,
            Path::new("node_modules/.pnpm/vitest@5.1.0/node_modules/vitest/vitest.mjs")
        );
    }

    #[test]
    fn resolves_nested_vitest_under_vite_plus() {
        let temp = TempDir::new().unwrap();
        let root = fs::canonicalize(temp.path()).unwrap();
        let vitest = root.join("node_modules/vite-plus/node_modules/vitest");
        write_vitest(&vitest);

        let (package, entry) = resolve_vitest_files(&root);
        assert_eq!(package, vitest.join("package.json"));
        assert_eq!(
            entry,
            Path::new("node_modules/vite-plus/node_modules/vitest/vitest.mjs")
        );
    }
}
