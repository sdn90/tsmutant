use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::cache::digest::{Digest, FieldHasher};
use crate::cache::inputs;
use crate::cache::node_files::refuse_files_that_node_loads;
use crate::cache::refusal::Refusal;
use crate::modules::build::ProjectBuild;
use crate::modules::closure::ImportClosure;
use crate::modules::graph::{GraphModule, ModuleContent, ModuleGraph};
use crate::modules::javascript::UnusedImports;
use crate::modules::manifest::{DependencyTarget, ModuleId, ModuleRecord};
use crate::modules::project::{ProjectRoot, is_installed};
use crate::suite::file::TestFileId;
use crate::workers::settings::{LoadedModules, StockLoads};

const VITEST: &str = "vitest";
const BUILTINS_INSIDE_THE_PROCESS: [&str; 23] = [
    "assert",
    "assert/strict",
    "async_hooks",
    "buffer",
    "console",
    "crypto",
    "diagnostics_channel",
    "events",
    "path",
    "path/posix",
    "path/win32",
    "perf_hooks",
    "punycode",
    "querystring",
    "stream",
    "stream/promises",
    "stream/web",
    "string_decoder",
    "timers",
    "timers/promises",
    "url",
    "util",
    "vm",
];
const PROCESS_BUILTIN: &str = "process";

pub type FileKeys = BTreeMap<TestFileId, Result<Digest, Refusal>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Surroundings {
    Modules,
    Environment,
    Project,
}

pub struct KeyInputs<'r> {
    project: &'r ProjectRoot,
    build: &'r ProjectBuild,
    store: &'r Path,
    outputs: Vec<PathBuf>,
    files: BTreeSet<TestFileId>,
    stock: Option<StockLoads>,
    program_and_settings: Result<Digest, Refusal>,
    modules: BTreeMap<&'r ModuleId, Digest>,
    packages: BTreeSet<&'r Path>,
}

struct SharedDigests<'r> {
    common: Digest,
    environment: Digest,
    project_entries: Result<Digest, Refusal>,
    packages: BTreeMap<&'r Path, Result<Digest, Refusal>>,
}

impl<'r> KeyInputs<'r> {
    pub fn new(
        project: &'r ProjectRoot,
        settings: &Path,
        build: &'r ProjectBuild,
        store: &'r Path,
        outputs: Vec<PathBuf>,
        files: BTreeSet<TestFileId>,
        stock: Option<StockLoads>,
    ) -> Self {
        Self {
            project,
            build,
            store,
            outputs,
            files,
            program_and_settings: program_and_settings(settings, stock.as_ref()),
            modules: build
                .manifest
                .modules
                .par_iter()
                .map(|record| (&record.id, module_digest(record, &build.graph)))
                .collect(),
            packages: build.graph.values().flat_map(packages_of).collect(),
            stock,
        }
    }

    pub fn read(&self) -> FileKeys {
        let surroundings: BTreeMap<_, _> = self
            .files
            .iter()
            .map(|&file| (file, self.surroundings_of(file)))
            .collect();
        let needs_project_entries = surroundings
            .values()
            .any(|needed| *needed == Ok(Surroundings::Project));
        let shared = self.shared_digests(needs_project_entries);
        surroundings
            .into_par_iter()
            .map(|(file, needed)| {
                let key = match (&shared, needed) {
                    (_, Err(refusal)) => Err(refusal),
                    (Err(refusal), _) => Err(refusal.clone()),
                    (Ok(shared), Ok(needed)) => self.file_key(file, needed, shared),
                };
                (file, key)
            })
            .collect()
    }

    fn shared_digests(&self, needs_project_entries: bool) -> Result<SharedDigests<'r>, Refusal> {
        refuse_files_that_node_loads(self.project.path(), env::vars_os())?;
        let common = FieldHasher::default()
            .add_digest(self.program_and_settings.clone()?)
            .add_digest(inputs::packages_visible_from(self.project.path())?)
            .add_digest(inputs::environment_without_shell_session())
            .finish();
        let project_entries = if needs_project_entries {
            inputs::project_entries(self.project, self.store, &self.outputs)
        } else {
            Ok(Digest::of(&[]))
        };
        Ok(SharedDigests {
            common,
            environment: inputs::environment_in_order(),
            project_entries,
            packages: self
                .packages
                .par_iter()
                .map(|&package| (package, inputs::packages_visible_from(package)))
                .collect(),
        })
    }

    fn file_key(
        &self,
        file: TestFileId,
        surroundings: Surroundings,
        shared: &SharedDigests<'r>,
    ) -> Result<Digest, Refusal> {
        let test_file = self.module_of(file).path();
        let mut key = FieldHasher::default();
        key.add_digest(shared.common)
            .add(test_file.as_os_str().as_encoded_bytes())
            .add_digest(inputs::file(test_file)?);
        match inputs::optional_file(&snapshot_of(test_file))? {
            Some(snapshot) => key.add("snapshot").add(snapshot),
            None => key.add("no snapshot"),
        };
        match surroundings {
            Surroundings::Modules => key.add("modules"),
            Surroundings::Environment => key.add("environment").add_digest(shared.environment),
            Surroundings::Project => key
                .add("project")
                .add_digest(shared.environment)
                .add_digest(shared.project_entries.clone()?),
        };
        for module in &self.closure(file).modules {
            key.add_digest(self.modules[module]);
            for package in packages_of(&self.build.graph[module]) {
                key.add_digest(shared.packages[package].clone()?);
            }
        }
        Ok(key.finish())
    }

    fn surroundings_of(&self, file: TestFileId) -> Result<Surroundings, Refusal> {
        let closure = self.closure(file);
        let needed = surroundings(closure, &self.build.graph)?;
        let Some(StockLoads {
            has_setup_files,
            by_test_file,
        }) = &self.stock
        else {
            return Ok(needed);
        };
        if *has_setup_files {
            return Err(Refusal::SetupFiles);
        }
        match by_test_file.get(self.module_of(file).path()) {
            Some(LoadedModules::Modules { modules })
                if modules
                    .iter()
                    .all(|module| closure.modules.contains(module)) =>
            {
                Ok(Surroundings::Project)
            }
            _ => Err(Refusal::ImportOutsideGraph),
        }
    }

    fn module_of(&self, file: TestFileId) -> &'r ModuleId {
        &self.build.manifest.test_files[file.0 as usize].module
    }

    pub fn closure(&self, file: TestFileId) -> &'r ImportClosure {
        &self.build.closures[self.module_of(file)]
    }
}

fn program_and_settings(settings: &Path, stock: Option<&StockLoads>) -> Result<Digest, Refusal> {
    let run_loop = match stock {
        None => "fast",
        Some(_) => "stock",
    };
    Ok(FieldHasher::default()
        .add_digest(inputs::program()?)
        .add(run_loop)
        .add_digest(inputs::settings(settings)?)
        .finish())
}

fn module_digest(record: &ModuleRecord, graph: &ModuleGraph) -> Digest {
    let module = &graph[&record.id];
    let unused_imports = match &module.content {
        ModuleContent::Script(script) => match script.unused_imports {
            UnusedImports::Keep => "keep",
            UnusedImports::Remove => "remove",
        },
        ModuleContent::Json => "json",
    };
    let is_mutated = if record.mutants.is_some() {
        "mutated"
    } else {
        "original"
    };
    let dependencies =
        serde_json::to_vec(&record.dependencies).expect("a dependency has only text keys");
    FieldHasher::default()
        .add(record.id.path().as_os_str().as_encoded_bytes())
        .add(&module.text)
        .add(unused_imports)
        .add(is_mutated)
        .add(dependencies)
        .finish()
}

fn surroundings(closure: &ImportClosure, graph: &ModuleGraph) -> Result<Surroundings, Refusal> {
    if closure.has_unsupported_import {
        return Err(Refusal::UnsupportedImport);
    }
    let mut uses_environment = false;
    let mut uses_package = false;
    for module in closure.modules.iter().map(|id| &graph[id]) {
        if let ModuleContent::Script(script) = &module.content {
            let references = &script.references;
            if references.has_computed_import {
                return Err(Refusal::ComputedImport);
            }
            if let Some(name) = references.name_that_reaches_outside {
                return Err(Refusal::NameReachesOutside(name));
            }
            uses_environment |= references.uses_environment;
        }
        for dependency in module.dependencies() {
            match &dependency.target {
                DependencyTarget::Builtin(name) => {
                    let name = name.strip_prefix("node:").unwrap_or(name);
                    if name == PROCESS_BUILTIN {
                        uses_environment = true;
                    } else if !BUILTINS_INSIDE_THE_PROCESS.contains(&name) {
                        return Err(Refusal::BuiltinReachesOutside(name.into()));
                    }
                }
                DependencyTarget::External(path) => {
                    if !is_installed(path) {
                        return Err(Refusal::LinkedPackage(path.clone()));
                    }
                    uses_package |= dependency.specifier != VITEST;
                }
                DependencyTarget::Module(_) | DependencyTarget::Unsupported(_) => {}
            }
        }
    }
    Ok(if uses_package {
        Surroundings::Project
    } else if uses_environment {
        Surroundings::Environment
    } else {
        Surroundings::Modules
    })
}

fn packages_of(module: &GraphModule) -> impl Iterator<Item = &Path> {
    module
        .dependencies()
        .iter()
        .filter_map(|dependency| match &dependency.target {
            DependencyTarget::External(path) => Some(path.as_path()),
            _ => None,
        })
}

fn snapshot_of(test_file: &Path) -> PathBuf {
    let mut name = test_file.file_name().unwrap_or_default().to_owned();
    name.push(".snap");
    test_file.with_file_name("__snapshots__").join(name)
}
