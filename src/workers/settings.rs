use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::modules::manifest::{ModuleId, SpecIdentity, TestFileRecord};
use crate::modules::resolve::ModuleAlias;
use crate::modules::spelling::spelled_as_on_disk;
use crate::workers::error::WorkerError;
use crate::workers::files::HarnessFiles;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockSpecEntry {
    pub path: PathBuf,
    pub project: String,
    pub pool: String,
    pub environment: String,
    pub config_digest: String,
}

impl StockSpecEntry {
    pub fn spec_identity(&self) -> SpecIdentity {
        SpecIdentity {
            project: self.project.clone(),
            pool: self.pool.clone(),
            environment: self.environment.clone(),
            config_digest: self.config_digest.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StockSpecLoad {
    pub path: PathBuf,
    pub project: String,
    pub pool: String,
    pub environment: String,
    pub config_digest: String,
    pub imports: LoadedModules,
    #[serde(default)]
    pub setup_files: Vec<PathBuf>,
    #[serde(default)]
    pub has_global_setup: bool,
}

impl StockSpecLoad {
    pub fn spec_identity(&self) -> SpecIdentity {
        SpecIdentity {
            project: self.project.clone(),
            pool: self.pool.clone(),
            environment: self.environment.clone(),
            config_digest: self.config_digest.clone(),
        }
    }

    pub fn entry(&self) -> StockSpecEntry {
        StockSpecEntry {
            path: self.path.clone(),
            project: self.project.clone(),
            pool: self.pool.clone(),
            environment: self.environment.clone(),
            config_digest: self.config_digest.clone(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuiteFiles {
    pub test_files: Vec<PathBuf>,
    #[serde(default)]
    pub setup_files: Vec<PathBuf>,
    #[serde(default)]
    pub specs: Vec<StockSpecEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoverageGlobs {
    pub include: Option<Vec<String>>,
    pub exclude: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FastSettings {
    pub test_files: Vec<PathBuf>,
    #[serde(default)]
    pub setup_files: Vec<PathBuf>,
    pub project_refusal: Option<String>,
    pub file_refusals: BTreeMap<PathBuf, String>,
    #[serde(default)]
    pub aliases: Vec<ModuleAlias>,
    #[serde(default)]
    pub coverage_include: Option<Vec<String>>,
    #[serde(default)]
    pub coverage_exclude: Vec<String>,
    #[serde(default)]
    pub replace_defines: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoadedModules {
    Modules { modules: Vec<ModuleId> },
    Unknown,
}

#[derive(Debug)]
pub struct StockSettings {
    pub test_files: Vec<PathBuf>,
    pub specs: Vec<StockSpecEntry>,
    pub loads: StockLoads,
    pub coverage: CoverageGlobs,
}

#[derive(Clone, Debug)]
pub struct StockLoads {
    pub setup_files: Vec<PathBuf>,
    pub has_global_setup: bool,
    pub by_test_file: BTreeMap<PathBuf, LoadedModules>,
    pub by_spec: BTreeMap<(PathBuf, SpecIdentity), StockSpecLoad>,
}

impl StockLoads {
    pub fn of_record(&self, record: &TestFileRecord) -> Option<&StockSpecLoad> {
        let spec = record.spec.as_ref()?;
        self.by_spec
            .get(&(record.module.path().to_path_buf(), spec.clone()))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StockSettingsFile {
    test_files: Vec<PathBuf>,
    imports: Vec<LoadedModules>,
    #[serde(default)]
    specs: Vec<StockSpecLoad>,
    setup_files: Vec<PathBuf>,
    has_global_setup: bool,
    #[serde(default)]
    coverage_include: Option<Vec<String>>,
    #[serde(default)]
    coverage_exclude: Vec<String>,
}

pub fn resolve_settings(
    harness: &HarnessFiles,
    project: &Path,
    output: &Path,
) -> Result<FastSettings, WorkerError> {
    run_resolver(&harness.settings_resolver(), project, output, None)?;
    read(output)
}

pub fn resolve_stock_settings(
    harness: &HarnessFiles,
    project: &Path,
    output: &Path,
    only: Option<&[&Path]>,
) -> Result<StockSettings, WorkerError> {
    run_resolver(&harness.stock_settings_resolver(), project, output, only)?;
    let StockSettingsFile {
        test_files,
        imports,
        specs,
        setup_files,
        has_global_setup,
        coverage_include,
        coverage_exclude,
    } = read(output)?;
    let spec_entries = specs.iter().map(StockSpecLoad::entry).collect();
    let by_spec = specs
        .into_iter()
        .map(|spec| {
            let key = (spelled_as_on_disk(&spec.path), spec.spec_identity());
            (key, spec)
        })
        .collect();
    Ok(StockSettings {
        loads: StockLoads {
            setup_files,
            has_global_setup,
            by_test_file: test_files.iter().cloned().zip(imports).collect(),
            by_spec,
        },
        test_files,
        specs: spec_entries,
        coverage: CoverageGlobs {
            include: coverage_include,
            exclude: coverage_exclude,
        },
    })
}

pub fn read_suite_files(settings: &Path) -> Result<SuiteFiles, WorkerError> {
    read(settings)
}

fn run_resolver(
    program: &Path,
    project: &Path,
    output: &Path,
    only: Option<&[&Path]>,
) -> Result<(), WorkerError> {
    let mut resolver = Command::new("node");
    resolver.arg(program).args([project, output]);
    if let Some(test_files) = only {
        let list = output.with_extension("test-files.json");
        let text = serde_json::to_vec(test_files).expect("a module path is UTF-8");
        fs::write(&list, text).map_err(|error| WorkerError::file(&list, error))?;
        resolver.arg(list);
    }
    let finished = resolver
        .current_dir(project)
        .output()
        .map_err(WorkerError::Launch)?;
    if finished.status.success() {
        return Ok(());
    }
    let errors = String::from_utf8_lossy(&finished.stderr);
    Err(WorkerError::Settings(errors.into()))
}

fn read<Settings: DeserializeOwned>(path: &Path) -> Result<Settings, WorkerError> {
    let text = fs::read_to_string(path).map_err(|error| WorkerError::file(path, error))?;
    serde_json::from_str(&text).map_err(|error| WorkerError::Settings(error.to_string()))
}
