use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;
use tempfile::TempDir;

pub struct Project {
    pub directory: TempDir,
}

pub struct Build {
    pub path: PathBuf,
    pub manifest: Value,
}

pub fn tsmutant(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tsmutant"))
        .args(arguments)
        .output()
        .unwrap()
}

pub fn build(project: &Path, out: &Path, mutate: &[&str]) -> Build {
    write_build("build", project, out, mutate)
}

pub fn instrument(project: &Path, out: &Path, mutate: &[&str]) -> Build {
    write_build("instrument", project, out, mutate)
}

fn write_build(command: &str, project: &Path, out: &Path, mutate: &[&str]) -> Build {
    let mut arguments = vec![command, project.to_str().unwrap()];
    arguments.extend(["--out", out.to_str().unwrap()]);
    arguments.extend(mutate.iter().flat_map(|glob| ["--mutate", glob]));
    let output = tsmutant(&arguments);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{errors}");
    Build::open(out)
}

impl Build {
    pub fn open(path: &Path) -> Self {
        let manifest = fs::read(path.join("manifest.json")).unwrap();
        Self {
            path: path.into(),
            manifest: serde_json::from_slice(&manifest).unwrap(),
        }
    }

    pub fn module(&self, suffix: &str) -> &Value {
        let modules = self.manifest["modules"].as_array().unwrap();
        let mut found = modules
            .iter()
            .filter(|module| module["id"].as_str().unwrap().ends_with(suffix));
        let module = found.next().unwrap_or_else(|| panic!("no {suffix}"));
        assert!(found.next().is_none(), "{suffix} is ambiguous");
        module
    }

    pub fn body(&self, module: &Value, build: &str) -> String {
        self.text(&module[build])
    }

    pub fn text(&self, name: &Value) -> String {
        fs::read_to_string(self.path.join(name.as_str().unwrap())).unwrap()
    }
}

impl Project {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let project = Self {
            directory: TempDir::new().unwrap(),
        };
        for (name, text) in files {
            let path = project.root().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        project
    }

    pub fn root(&self) -> PathBuf {
        self.directory.path().canonicalize().unwrap()
    }

    pub fn build(&self) -> Build {
        build(&self.root(), &self.root().join("out"), &[])
    }
}
