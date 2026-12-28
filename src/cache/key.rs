use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use rayon::prelude::*;

use crate::cache::digest::{Digest, FieldHasher};
use crate::cache::inputs;
use crate::cache::node_files::refuse_files_that_node_loads;
use crate::cache::refusal::Refusal;
use crate::cache::setup_files::{SetupFileResult, SetupFiles, read_setup_files};
use crate::modules::build::ProjectBuild;
use crate::modules::closure::ImportClosure;
use crate::modules::discovery::entries_below;
use crate::modules::graph::{GraphModule, ModuleContent, ModuleGraph};
use crate::modules::javascript::UnusedImports;
use crate::modules::manifest::{DependencyTarget, ModuleId, TestFileRecord};
use crate::modules::project::{ProjectRoot, is_installed};
use crate::suite::file::TestFileId;
use crate::workers::protocol::ObservedInputs;
use crate::workers::settings::{LoadedModules, StockLoads, StockSpecLoad};

pub type FileKeys = BTreeMap<TestFileId, Result<Digest, Refusal>>;

pub type ProjectEntries = OnceLock<Result<Digest, Refusal>>;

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
        let setup_paths: Vec<PathBuf> = stock
            .as_ref()
            .map(|loads| {
                let mut paths: BTreeSet<PathBuf> = loads.setup_files.iter().cloned().collect();
                for spec in loads.by_spec.values() {
                    paths.extend(spec.setup_files.iter().cloned());
                }
                paths.into_iter().collect()
            })
            .unwrap_or_default();
        let setup_files = read_setup_files(project, &setup_paths, &modules);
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
        let shared = self.shared_digests();
        self.files
            .par_iter()
            .map(|&file| {
                let key = self
                    .refuse(file)
                    .and_then(|()| self.base_key(file, shared.as_ref().map_err(Refusal::clone)?));
                (file, key)
            })
            .collect()
    }

    fn shared_digests(&self) -> Result<SharedDigests<'_>, Refusal> {
        refuse_files_that_node_loads(self.project.path(), env::vars_os())?;
        let mut common = FieldHasher::default();
        common
            .add_digest(self.program_and_settings.clone()?)
            .add_digest(inputs::packages_visible_from(self.project.path())?)
            .add_digest(inputs::runtime_environment());
        if self.stock.is_some() {
            common.add_digest(self.files_that_are_not_modules()?);
        }
        Ok(SharedDigests {
            common: common.finish(),
            packages: self
                .all_packages()
                .into_par_iter()
                .map(|package| (package, inputs::packages_visible_from(package)))
                .collect(),
        })
    }

    fn files_that_are_not_modules(&self) -> Result<Digest, Refusal> {
        let of_setup_files = self.setup_files.values().flatten();
        let modules: BTreeSet<_> = of_setup_files
            .flat_map(|setup_file| &setup_file.closure.modules)
            .chain(self.build.graph.keys())
            .map(ModuleId::path)
            .collect();
        inputs::project_entries(self.project, self.store, |path| {
            self.is_output(path) || modules.contains(path)
        })
    }

    fn is_output(&self, path: &Path) -> bool {
        self.outputs.iter().any(|output| output == path)
    }

    fn base_key(&self, file: TestFileId, shared: &SharedDigests<'_>) -> Result<Digest, Refusal> {
        let record = self.record_of(file);
        let test_file = record.module.path();
        let mut key = FieldHasher::default();
        key.add_digest(shared.common)
            .add(test_file.as_os_str().as_encoded_bytes())
            .add_digest(inputs::file(test_file)?);
        if let Some(spec) = &record.spec {
            key.add("spec")
                .add(&spec.project)
                .add(&spec.pool)
                .add(&spec.environment)
                .add(&spec.config_digest);
        }
        match inputs::optional_file(&snapshot_of(test_file))? {
            Some(snapshot) => key.add("snapshot").add(snapshot),
            None => key.add("no snapshot"),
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

    pub fn observed_digest(
        &self,
        observed: &ObservedInputs,
        project_entries: &ProjectEntries,
    ) -> Result<Digest, Refusal> {
        if let Some(effect) = &observed.external_effect {
            return Err(Refusal::ExternalEffect(effect.clone()));
        }
        let mut digest = FieldHasher::default();
        digest.add_digest(inputs::observed_env_digest(observed, inputs::variable));
        for path in &observed.fs_reads {
            digest
                .add(path)
                .add_digest(inputs::observed_path_digest(self.project, path)?);
        }
        if observed.loaded_native_addon {
            let entries = project_entries.get_or_init(|| {
                inputs::project_entries(self.project, self.store, |path| self.is_output(path))
            });
            digest.add("native addon").add_digest(entries.clone()?);
        }
        Ok(digest.finish())
    }

    pub fn has_changed_since(&self, time: SystemTime, observed: &ObservedInputs) -> bool {
        let is_newer = |path: &Path| inputs::has_changed_since(path, time);
        let mut reads = observed.fs_reads.iter();
        reads.any(|path| is_newer(&self.project.path().join(path)))
            || observed.loaded_native_addon
                && entries_below(self.project.path(), Some(self.store)).is_ok_and(|entries| {
                    let mut paths = entries.iter().map(|entry| entry.path.as_path());
                    paths.any(|path| !self.is_output(path) && is_newer(path))
                })
    }

    fn refuse(&self, file: TestFileId) -> Result<(), Refusal> {
        refuse_unknown_modules(self.import_closure(file), &self.build.graph)?;
        let Some(stock) = &self.stock else {
            return Ok(());
        };
        let has_global_setup = self
            .spec_load(file)
            .map_or(stock.has_global_setup, |spec| spec.has_global_setup);
        if has_global_setup {
            return Err(Refusal::GlobalSetup);
        }
        if let Some(refusal) = self.setup_files_of(file).find_map(|it| it.as_ref().err()) {
            return Err(refusal.clone());
        }
        let closure = self.closure_with_setup_files(file);
        match self.loaded_by_vitest(file) {
            Some(modules) if modules.iter().all(|id| closure.modules.contains(id)) => Ok(()),
            _ => Err(Refusal::ImportOutsideGraph),
        }
    }

    fn spec_load(&self, file: TestFileId) -> Option<&StockSpecLoad> {
        self.stock.as_ref()?.of_record(self.record_of(file))
    }

    fn loaded_by_vitest(&self, file: TestFileId) -> Option<&[ModuleId]> {
        let loads = self.stock.as_ref()?;
        let loaded = self
            .spec_load(file)
            .map(|spec| &spec.imports)
            .or_else(|| loads.by_test_file.get(self.module_of(file).path()))?;
        match loaded {
            LoadedModules::Modules { modules } => Some(modules),
            LoadedModules::Unknown => None,
        }
    }

    fn setup_files_of(&self, file: TestFileId) -> impl Iterator<Item = &SetupFileResult> {
        let spec_setup_files = self.spec_load(file).map(|spec| &spec.setup_files);
        let loaded = if spec_setup_files.is_some() {
            None
        } else {
            self.loaded_by_vitest(file)
        };
        self.setup_files
            .iter()
            .filter(move |(path, _)| match spec_setup_files {
                Some(files) => files.contains(path),
                None => {
                    loaded.is_none_or(|modules| modules.iter().any(|id| id.path() == path.as_path()))
                }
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

    fn record_of(&self, file: TestFileId) -> &'r TestFileRecord {
        &self.build.manifest.test_files[file.0 as usize]
    }

    fn module_of(&self, file: TestFileId) -> &'r ModuleId {
        &self.record_of(file).module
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

pub fn refuse_unknown_modules(closure: &ImportClosure, graph: &ModuleGraph) -> Result<(), Refusal> {
    if closure.has_unsupported_import {
        return Err(Refusal::UnsupportedImport);
    }
    for module in closure.modules.iter().map(|id| &graph[id]) {
        if let ModuleContent::Script(script) = &module.content
            && script.references.has_computed_import
        {
            return Err(Refusal::ComputedImport);
        }
        if let Some(linked) = packages_of(module).find(|path| !is_installed(path)) {
            return Err(Refusal::LinkedPackage(linked.into()));
        }
    }
    Ok(())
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
