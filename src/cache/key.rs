use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::cache::digest::{Digest, FieldHasher};
use crate::cache::inputs;
use crate::cache::node_files::refuse_files_that_node_loads;
use crate::cache::refusal::Refusal;
use crate::cache::setup_files::{SetupFileResult, SetupFiles, read_setup_files};
use crate::modules::build::ProjectBuild;
use crate::modules::closure::ImportClosure;
use crate::modules::graph::{GraphModule, ModuleContent, ModuleGraph};
use crate::modules::javascript::UnusedImports;
use crate::modules::manifest::{DependencyTarget, ModuleId};
use crate::modules::project::{ProjectRoot, is_installed};
use crate::suite::file::TestFileId;
use crate::workers::settings::{LoadedModules, StockLoads};

const VITEST_SPECIFIERS: [&str; 2] = ["vitest", "vite-plus/test"];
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
pub enum Surroundings {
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
    setup_files: SetupFiles,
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
        let modules = build
            .manifest
            .modules
            .par_iter()
            .map(|record| {
                let module = &build.graph[&record.id];
                let digest = module_digest(&record.id, module, record.mutants.is_some());
                (&record.id, digest)
            })
            .collect();
        let setup_paths = stock.as_ref().map_or(&[][..], |loads| &loads.setup_files);
        let setup_files = read_setup_files(project, setup_paths, &modules);
        Self {
            project,
            build,
            store,
            outputs,
            files,
            program_and_settings: program_and_settings(settings, stock.as_ref()),
            modules,
            packages: build.graph.values().flat_map(packages_of).collect(),
            stock,
            setup_files,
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

    fn shared_digests(&self, needs_project_entries: bool) -> Result<SharedDigests<'_>, Refusal> {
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
                .all_packages()
                .into_par_iter()
                .map(|package| (package, inputs::packages_visible_from(package)))
                .collect(),
        })
    }

    fn file_key(
        &self,
        file: TestFileId,
        surroundings: Surroundings,
        shared: &SharedDigests<'_>,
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
        for module in &self.import_closure(file).modules {
            key.add_digest(self.modules[module]);
            for package in packages_of(&self.build.graph[module]) {
                key.add_digest(shared.packages[package].clone()?);
            }
        }
        for setup_file in self.setup_files_of(file) {
            let setup_file = setup_file.as_ref().map_err(Refusal::clone)?;
            key.add("setup file").add_digest(setup_file.modules);
            for package in &setup_file.packages {
                key.add_digest(shared.packages[package.as_path()].clone()?);
            }
        }
        Ok(key.finish())
    }

    fn surroundings_of(&self, file: TestFileId) -> Result<Surroundings, Refusal> {
        let needed = surroundings(self.import_closure(file), &self.build.graph)?;
        let Some(stock) = &self.stock else {
            return Ok(needed);
        };
        if stock.has_global_setup {
            return Err(Refusal::GlobalSetup);
        }
        if let Some(refusal) = self.setup_files_of(file).find_map(|it| it.as_ref().err()) {
            return Err(refusal.clone());
        }
        let closure = self.closure_with_setup_files(file);
        match self.loaded_by_vitest(file) {
            Some(modules) if modules.iter().all(|id| closure.modules.contains(id)) => {
                Ok(Surroundings::Project)
            }
            _ => Err(Refusal::ImportOutsideGraph),
        }
    }

    fn loaded_by_vitest(&self, file: TestFileId) -> Option<&[ModuleId]> {
        let loads = self.stock.as_ref()?;
        match loads.by_test_file.get(self.module_of(file).path())? {
            LoadedModules::Modules { modules } => Some(modules),
            LoadedModules::Unknown => None,
        }
    }

    fn setup_files_of(&self, file: TestFileId) -> impl Iterator<Item = &SetupFileResult> {
        let loaded = self.loaded_by_vitest(file);
        self.setup_files
            .iter()
            .filter(move |(path, _)| {
                loaded.is_none_or(|modules| modules.iter().any(|id| id.path() == path.as_path()))
            })
            .map(|(_, setup_file)| setup_file)
    }

    fn all_packages(&self) -> BTreeSet<&Path> {
        let of_setup_files = self.setup_files.values().flatten();
        of_setup_files
            .flat_map(|setup_file| setup_file.packages.iter().map(PathBuf::as_path))
            .chain(self.packages.iter().copied())
            .collect()
    }

    fn module_of(&self, file: TestFileId) -> &'r ModuleId {
        &self.build.manifest.test_files[file.0 as usize].module
    }

    fn import_closure(&self, file: TestFileId) -> &'r ImportClosure {
        &self.build.closures[self.module_of(file)]
    }

    pub fn closure_with_setup_files(&self, file: TestFileId) -> ImportClosure {
        let test_file = self.import_closure(file);
        let setup_files = self.setup_files_of(file).flatten();
        ImportClosure {
            modules: setup_files
                .flat_map(|setup_file| &setup_file.closure.modules)
                .chain(&test_file.modules)
                .cloned()
                .collect(),
            has_unsupported_import: test_file.has_unsupported_import,
        }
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

pub fn module_digest(id: &ModuleId, module: &GraphModule, is_mutated: bool) -> Digest {
    let unused_imports = match &module.content {
        ModuleContent::Script(script) => match script.unused_imports {
            UnusedImports::Keep => "keep",
            UnusedImports::Remove => "remove",
        },
        ModuleContent::Json => "json",
    };
    let build = if is_mutated { "mutated" } else { "original" };
    let dependencies =
        serde_json::to_vec(module.dependencies()).expect("a dependency has only text keys");
    FieldHasher::default()
        .add(id.path().as_os_str().as_encoded_bytes())
        .add(&module.text)
        .add(unused_imports)
        .add(build)
        .add(dependencies)
        .finish()
}

pub fn surroundings(closure: &ImportClosure, graph: &ModuleGraph) -> Result<Surroundings, Refusal> {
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
                    uses_package |= !VITEST_SPECIFIERS.contains(&dependency.specifier.as_str());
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

pub fn packages_of(module: &GraphModule) -> impl Iterator<Item = &Path> {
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
