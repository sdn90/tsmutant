use std::fs;
use std::io::{Write, stderr};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use crate::report::Report;

const REPORT: &str = "reports/mutation.json";
const CORPUS_VARIABLE: &str = "TSMUTANT_CORPUS";

pub struct Project {
    directory: TempDir,
}

pub struct FinishedRun {
    pub report: Report,
    pub output: String,
}

pub fn corpus() -> Option<PathBuf> {
    let corpus = std::env::var_os(CORPUS_VARIABLE).map(PathBuf::from);
    if corpus.is_none() {
        let _ = writeln!(
            stderr(),
            "SKIPPED: set {CORPUS_VARIABLE} to an es-toolkit checkout with node_modules"
        );
    }
    corpus
}

impl Project {
    pub fn with_dependencies_of(corpus: &Path) -> Self {
        let project = Self {
            directory: TempDir::new().unwrap(),
        };
        let dependencies = project.path("node_modules");
        fs::create_dir(&dependencies).unwrap();
        for entry in fs::read_dir(corpus.join("node_modules")).unwrap() {
            let entry = entry.unwrap();
            if !entry.file_name().to_string_lossy().starts_with('.') {
                symlink(entry.path(), dependencies.join(entry.file_name())).unwrap();
            }
        }
        project
    }

    pub fn command(&self, options: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tsmutant"));
        command
            .arg("run")
            .arg(self.directory.path())
            .arg("--report")
            .arg(self.path(REPORT))
            .args(options);
        command
    }

    pub fn path(&self, inside: &str) -> PathBuf {
        self.directory.path().join(inside)
    }

    pub fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn copy(&self, from: &Path) {
        let copied = Command::new("cp")
            .arg("-R")
            .args([from, self.directory.path()])
            .status()
            .unwrap();
        assert!(copied.success());
    }

    pub fn run(&self, options: &[&str]) -> FinishedRun {
        self.run_with_variables(options, &[])
    }

    pub fn run_with_variables(&self, options: &[&str], variables: &[(&str, &str)]) -> FinishedRun {
        let report = self.path(REPORT);
        let output = self
            .command(options)
            .envs(variables.iter().copied())
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{errors}");
        FinishedRun {
            report: Report::read(&report),
            output: String::from_utf8(output.stdout).unwrap(),
        }
    }
}
