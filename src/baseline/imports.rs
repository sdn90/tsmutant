use std::collections::{BTreeMap, BTreeSet};

use crate::modules::build::ProjectBuild;
use crate::modules::graph::ModuleContent;
use crate::modules::manifest::{DependencyTarget, Manifest, ModuleId, MutantRange};
use crate::suite::file::TestFileId;
use crate::workers::settings::{LoadedModules, StockLoads};

pub type MutantsInImports = BTreeMap<TestFileId, Vec<MutantRange>>;

pub fn mutants_in_loaded_modules(manifest: &Manifest, loads: &StockLoads) -> MutantsInImports {
    let ranges: BTreeMap<_, _> = manifest
        .modules
        .iter()
        .filter_map(|module| Some((&module.id, module.mutants?)))
        .collect();
    manifest
        .test_files
        .iter()
        .map(|file| {
            let loaded = loads
                .of_record(file)
                .map(|spec| &spec.imports)
                .or_else(|| loads.by_test_file.get(file.module.path()));
            let ranges = match loaded {
                Some(LoadedModules::Modules { modules }) => modules
                    .iter()
                    .filter_map(|module| ranges.get(module).copied())
                    .collect(),
                Some(LoadedModules::Unknown) | None => ranges.values().copied().collect(),
            };
            (TestFileId(file.id), ranges)
        })
        .filter(|(_, ranges): &(_, Vec<_>)| !ranges.is_empty())
        .collect()
}

pub fn files_with_unnamed_imports(build: &ProjectBuild) -> BTreeSet<TestFileId> {
    let modules_with_unnamed_imports: Vec<_> = build
        .graph
        .iter()
        .filter(|(_, module)| match &module.content {
            ModuleContent::Script(script) => {
                script.references.has_computed_import
                    || script.references.has_call_that_loads_a_module
            }
            ModuleContent::Json => false,
        })
        .map(|(id, _)| id)
        .collect();
    build
        .manifest
        .test_files
        .iter()
        .filter(|file| {
            let closure = &build.closures[&file.module];
            closure.has_unsupported_import
                || modules_with_unnamed_imports
                    .iter()
                    .any(|module| closure.modules.contains(*module))
        })
        .map(|file| TestFileId(file.id))
        .collect()
}

pub fn mutants_in_imports(manifest: &Manifest) -> MutantsInImports {
    let modules: BTreeMap<_, _> = manifest
        .modules
        .iter()
        .map(|module| (&module.id, module))
        .collect();
    let ranges_below = |test_file: &ModuleId| -> Vec<MutantRange> {
        let mut pending: Vec<_> = manifest.setup_files.iter().chain([test_file]).collect();
        let mut seen: BTreeSet<_> = pending.iter().copied().collect();
        let mut ranges = vec![];
        while let Some(module) = pending.pop().and_then(|id| modules.get(id)) {
            ranges.extend(module.mutants);
            for dependency in &module.dependencies {
                if let DependencyTarget::Module(id) = &dependency.target
                    && seen.insert(id)
                {
                    pending.push(id);
                }
            }
        }
        ranges
    };
    manifest
        .test_files
        .iter()
        .map(|file| (TestFileId(file.id), ranges_below(&file.module)))
        .filter(|(_, ranges)| !ranges.is_empty())
        .collect()
}
