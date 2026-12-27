use std::collections::{BTreeMap, BTreeSet};

use rayon::prelude::*;

use crate::modules::discovery::SourceFiles;
use crate::modules::error::BuildError;
use crate::modules::graph::{ModuleGraph, load_graph};
use crate::modules::manifest::{DependencyTarget, ModuleId};
use crate::modules::project::ProjectRoot;

#[derive(Debug, PartialEq, Eq)]
pub struct ImportClosure {
    pub modules: BTreeSet<ModuleId>,
    pub has_unsupported_import: bool,
}

pub fn test_file_closures(
    root: &ProjectRoot,
    files: &SourceFiles,
) -> Result<BTreeMap<ModuleId, ImportClosure>, BuildError> {
    Ok(closures_in(&load_graph(root, files)?, files))
}

pub fn closures_in(graph: &ModuleGraph, files: &SourceFiles) -> BTreeMap<ModuleId, ImportClosure> {
    files
        .tests
        .par_iter()
        .map(|test_file| {
            (
                test_file.clone(),
                closure_of(test_file, &files.setup_files, graph),
            )
        })
        .collect()
}

fn closure_of(
    test_file: &ModuleId,
    setup_files: &BTreeSet<ModuleId>,
    graph: &ModuleGraph,
) -> ImportClosure {
    let mut pending: Vec<_> = setup_files.iter().chain([test_file]).collect();
    let mut closure = ImportClosure {
        modules: pending.iter().copied().cloned().collect(),
        has_unsupported_import: false,
    };
    while let Some(id) = pending.pop() {
        for dependency in graph[id].dependencies() {
            match &dependency.target {
                DependencyTarget::Module(imported) => {
                    if closure.modules.insert(imported.clone()) {
                        pending.push(imported);
                    }
                }
                DependencyTarget::Unsupported(_) => closure.has_unsupported_import = true,
                DependencyTarget::External(_) | DependencyTarget::Builtin(_) => {}
            }
        }
    }
    closure
}
