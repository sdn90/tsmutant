use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use rayon::prelude::*;

use crate::cache::digest::{Digest, FieldHasher};
use crate::cache::key::{module_digest, packages_of, refuse_unknown_modules};
use crate::cache::refusal::Refusal;
use crate::modules::closure::{ImportClosure, closures_in};
use crate::modules::discovery::SourceFiles;
use crate::modules::graph::load_graph;
use crate::modules::manifest::ModuleId;
use crate::modules::project::ProjectRoot;

pub struct SetupFile {
    pub closure: ImportClosure,
    pub modules: Digest,
    pub packages: BTreeSet<PathBuf>,
}

pub type SetupFileResult = Result<SetupFile, Refusal>;
pub type SetupFiles = BTreeMap<PathBuf, SetupFileResult>;

pub fn read_setup_files(
    project: &ProjectRoot,
    paths: &[PathBuf],
    built_modules: &BTreeMap<&ModuleId, Digest>,
) -> SetupFiles {
    paths
        .par_iter()
        .map(|path| {
            let file = read_setup_file(project, path, built_modules).map_err(|reason| {
                Refusal::SetupFile {
                    file: path.clone(),
                    reason: Box::new(reason),
                }
            });
            (path.clone(), file)
        })
        .collect()
}

fn read_setup_file(
    project: &ProjectRoot,
    path: &Path,
    built_modules: &BTreeMap<&ModuleId, Digest>,
) -> Result<SetupFile, Refusal> {
    let id = ModuleId::from_path(path)
        .filter(|_| project.owns(path))
        .ok_or(Refusal::NotAProjectModule)?;
    let files = SourceFiles {
        tests: BTreeSet::from([id.clone()]),
        ..SourceFiles::default()
    };
    let graph = load_graph(project, &files).map_err(|_| Refusal::NotAProjectModule)?;
    let closure = closures_in(&graph, &files)
        .remove(&id)
        .ok_or(Refusal::NotAProjectModule)?;
    refuse_unknown_modules(&closure, &graph)?;
    let mut modules = FieldHasher::default();
    for (id, module) in &graph {
        modules.add_digest(match built_modules.get(id) {
            Some(&digest) => digest,
            None => module_digest(id, module, false),
        });
    }
    Ok(SetupFile {
        closure,
        modules: modules.finish(),
        packages: graph
            .values()
            .flat_map(packages_of)
            .map(Path::to_owned)
            .collect(),
    })
}
