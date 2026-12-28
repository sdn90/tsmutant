use std::collections::BTreeMap;
use std::path::Path;

use oxc::allocator::Allocator;
use oxc::transformer_plugins::ReplaceGlobalDefinesConfig;
use rayon::prelude::*;

use crate::modules::closure::{ImportClosure, closures_in};
use crate::modules::discovery::SourceFiles;
use crate::modules::error::{BuildError, ModuleError, all_or_errors};
use crate::modules::graph::{
    GraphModule, ModuleContent, ModuleGraph, Script, load_graph_with_aliases,
};
use crate::modules::javascript::{
    apply_defines, json_module_body, module_runner_body, strip_types,
};
use crate::modules::manifest::{Manifest, ModuleId, ModuleRecord, MutantRange, TestFileRecord};
use crate::modules::numbering::{MutatedSource, number_mutants};
use crate::modules::output::StagedOutput;
use crate::modules::project::ProjectRoot;
use crate::modules::resolve::ModuleAlias;
use crate::mutants::collect::collect_sites;
use crate::mutants::id::MutantId;
use crate::mutants::instrument::{baseline_build, mutant_build};
use crate::mutants::site::SiteTable;
use crate::mutants::source;

pub struct ProjectBuild {
    pub manifest: Manifest,
    pub graph: ModuleGraph,
    pub closures: BTreeMap<ModuleId, ImportClosure>,
}

enum ModuleBodies {
    Shared(String),
    PerBuild { baseline: String, mutant: String },
}

#[derive(Default)]
pub struct BuildOptions<'a> {
    pub aliases: &'a [ModuleAlias],
    pub defines: Option<&'a ReplaceGlobalDefinesConfig>,
}

pub fn build_project(
    root: &ProjectRoot,
    files: &SourceFiles,
    directory: &Path,
) -> Result<ProjectBuild, BuildError> {
    build_project_with_options(root, files, directory, &BuildOptions::default())
}

pub fn build_project_with_options(
    root: &ProjectRoot,
    files: &SourceFiles,
    directory: &Path,
    options: &BuildOptions<'_>,
) -> Result<ProjectBuild, BuildError> {
    let output = StagedOutput::create(directory)?;
    let graph = load_graph_with_aliases(root, files, options.aliases)?;
    let numbered = number_mutants(&mutated_sources(files, &graph))?;
    let bodies = graph
        .par_iter()
        .map(|(id, module)| {
            module_bodies(id, module, numbered.ranges.get(id).copied(), options.defines)
        })
        .collect();
    let paths = all_or_errors(bodies)?
        .into_par_iter()
        .enumerate()
        .map(|(index, bodies)| write_bodies(&output, index, &bodies))
        .collect::<Result<Vec<_>, _>>()?;
    let manifest = Manifest {
        root: root.path().into(),
        modules: graph
            .iter()
            .zip(paths)
            .map(|((id, module), (baseline, mutant))| ModuleRecord {
                id: id.clone(),
                baseline,
                mutant,
                dependencies: module.dependencies().into(),
                mutants: numbered.ranges.get(id).copied(),
            })
            .collect(),
        test_files: if files.specs.is_empty() {
            (0..)
                .zip(&files.tests)
                .map(|(id, module)| TestFileRecord {
                    id,
                    module: module.clone(),
                    spec: None,
                })
                .collect()
        } else {
            (0..)
                .zip(&files.specs)
                .map(|(id, (module, spec))| TestFileRecord {
                    id,
                    module: module.clone(),
                    spec: Some(spec.clone()),
                })
                .collect()
        },
        setup_files: files.setup_files.iter().cloned().collect(),
        mutants: numbered.records,
        modules_using_switch_name: numbered.modules_using_switch_name,
    };
    output.finish(&manifest)?;
    Ok(ProjectBuild {
        closures: closures_in(&graph, files),
        manifest,
        graph,
    })
}

fn mutated_sources<'g>(
    files: &SourceFiles,
    graph: &'g ModuleGraph,
) -> BTreeMap<ModuleId, MutatedSource<'g>> {
    files
        .mutated
        .iter()
        .map(|(id, &source_type)| {
            let text = &graph[id].text;
            (id.clone(), MutatedSource { source_type, text })
        })
        .collect()
}

fn write_bodies(
    output: &StagedOutput<Manifest>,
    index: usize,
    bodies: &ModuleBodies,
) -> Result<(String, String), BuildError> {
    let baseline_path = format!("modules/{index}.baseline.js");
    match bodies {
        ModuleBodies::Shared(body) => {
            output.write(&baseline_path, body)?;
            Ok((baseline_path.clone(), baseline_path))
        }
        ModuleBodies::PerBuild { baseline, mutant } => {
            let mutant_path = format!("modules/{index}.mutant.js");
            output.write(&baseline_path, baseline)?;
            output.write(&mutant_path, mutant)?;
            Ok((baseline_path, mutant_path))
        }
    }
}

fn module_bodies(
    id: &ModuleId,
    module: &GraphModule,
    mutants: Option<MutantRange>,
    defines: Option<&ReplaceGlobalDefinesConfig>,
) -> Result<ModuleBodies, ModuleError> {
    match &module.content {
        ModuleContent::Script(script) => script_bodies(id, &module.text, script, mutants, defines),
        ModuleContent::Json => json_module_body(id, &module.text)
            .map(ModuleBodies::Shared)
            .map_err(|error| ModuleError::new(id, error)),
    }
}

fn script_bodies(
    id: &ModuleId,
    text: &str,
    script: &Script,
    mutants: Option<MutantRange>,
    defines: Option<&ReplaceGlobalDefinesConfig>,
) -> Result<ModuleBodies, ModuleError> {
    let allocator = Allocator::default();
    let failed = |errors| ModuleError::from_diagnostics(id, text, errors);
    let original = source::parse(&allocator, text, script.source_type).map_err(failed)?;
    let body = |mut program| {
        let scoping = strip_types(&allocator, id.path(), script.unused_imports, &mut program)?;
        let scoping = match defines {
            Some(defines) => apply_defines(&allocator, defines, &mut program, scoping),
            None => scoping,
        };
        Ok(module_runner_body(&allocator, id, program, scoping))
    };
    let Some(range) = mutants else {
        let without_mutants = mutant_build(&allocator, &original, &SiteTable::default());
        return body(without_mutants)
            .map(ModuleBodies::Shared)
            .map_err(failed);
    };
    let sites = collect_sites(&allocator, &original, MutantId(range.first));
    Ok(ModuleBodies::PerBuild {
        baseline: body(baseline_build(&allocator, &original, &sites)).map_err(failed)?,
        mutant: body(mutant_build(&allocator, &original, &sites)).map_err(failed)?,
    })
}
