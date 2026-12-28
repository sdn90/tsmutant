use std::fmt;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub root: PathBuf,
    pub modules: Vec<ModuleRecord>,
    pub test_files: Vec<TestFileRecord>,
    #[serde(default)]
    pub setup_files: Vec<ModuleId>,
    pub mutants: Vec<MutantRecord>,
    #[serde(default)]
    pub modules_using_switch_name: Vec<ModuleId>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ModuleId(String);

impl ModuleId {
    pub fn from_path(path: &Path) -> Option<Self> {
        path.to_str().map(|path| Self(path.into()))
    }

    pub fn path(&self) -> &Path {
        Path::new(&self.0)
    }
}

impl fmt::Display for ModuleId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleRecord {
    pub id: ModuleId,
    pub baseline: String,
    pub mutant: String,
    pub dependencies: Vec<Dependency>,
    pub mutants: Option<MutantRange>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dependency {
    pub specifier: String,
    #[serde(flatten)]
    pub target: DependencyTarget,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DependencyTarget {
    Module(ModuleId),
    External(PathBuf),
    Builtin(String),
    Unsupported(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutantRange {
    pub first: NonZeroU32,
    pub count: NonZeroU32,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpecIdentity {
    pub project: String,
    pub pool: String,
    pub environment: String,
    pub config_digest: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestFileRecord {
    pub id: u32,
    pub module: ModuleId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<SpecIdentity>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MutantRecord {
    pub id: NonZeroU32,
    pub module: ModuleId,
    pub mutator: String,
    #[serde(rename = "start")]
    pub start_byte: u32,
    #[serde(rename = "end")]
    pub end_byte: u32,
    pub replacement: String,
}
