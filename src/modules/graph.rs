use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use oxc::allocator::Allocator;
use oxc::span::SourceType;
use rayon::prelude::*;

use crate::modules::discovery::SourceFiles;
use crate::modules::error::{BuildError, ModuleError, all_or_errors};
use crate::modules::format::ModuleFormat;
use crate::modules::javascript::{UnusedImports, strip_types};
use crate::modules::manifest::{Dependency, DependencyTarget, ModuleId};
use crate::modules::project::ProjectRoot;
use crate::modules::resolve::{ModuleAlias, ModuleResolver};
use crate::modules::specifiers::{ModuleReferences, module_references};
use crate::mutants::source;

pub struct GraphModule {
    pub text: String,
    pub content: ModuleContent,
}

pub enum ModuleContent {
    Script(Script),
    Json,
}

pub struct Script {
    pub source_type: SourceType,
    pub unused_imports: UnusedImports,
    pub dependencies: Vec<Dependency>,
    pub references: ModuleReferences,
}

impl GraphModule {
    pub fn dependencies(&self) -> &[Dependency] {
        match &self.content {
            ModuleContent::Script(script) => &script.dependencies,
            ModuleContent::Json => &[],
        }
    }
}

pub type ModuleGraph = BTreeMap<ModuleId, GraphModule>;

pub fn load_graph(root: &ProjectRoot, files: &SourceFiles) -> Result<ModuleGraph, BuildError> {
    load_graph_with(&ModuleResolver::new(root, files), files)
}

pub fn load_graph_with_aliases(
    root: &ProjectRoot,
    files: &SourceFiles,
    aliases: &[ModuleAlias],
) -> Result<ModuleGraph, BuildError> {
    load_graph_with(&ModuleResolver::with_aliases(root, files, aliases), files)
}

fn load_graph_with(
    resolver: &ModuleResolver<'_>,
    files: &SourceFiles,
) -> Result<ModuleGraph, BuildError> {
    let mut graph = ModuleGraph::new();
    let mut frontier: BTreeSet<ModuleId> = files
        .tests
        .iter()
        .chain(&files.setup_files)
        .chain(files.mutated.keys())
        .cloned()
        .collect();
    while !frontier.is_empty() {
        let loaded = frontier
            .par_iter()
            .map(|id| Ok((id.clone(), load_module(resolver, id)?)))
            .collect();
        graph.extend(all_or_errors(loaded)?);
        frontier = graph
            .iter()
            .filter(|(id, _)| frontier.contains(id))
            .flat_map(|(_, module)| module.dependencies())
            .filter_map(|dependency| match &dependency.target {
                DependencyTarget::Module(id) if !graph.contains_key(id) => Some(id.clone()),
                _ => None,
            })
            .collect();
    }
    Ok(graph)
}

pub fn read_module(id: &ModuleId) -> Result<String, ModuleError> {
    fs::read_to_string(id.path()).map_err(|error| ModuleError::new(id, error))
}

fn load_module(resolver: &ModuleResolver<'_>, id: &ModuleId) -> Result<GraphModule, ModuleError> {
    let text = read_module(id)?;
    let content = match ModuleFormat::of(id.path()) {
        Some(ModuleFormat::Script(source_type)) => {
            let unused_imports = resolver
                .unused_imports(id)
                .map_err(|error| ModuleError::new(id, error))?;
            let allocator = Allocator::default();
            let references = source::parse(&allocator, &text, source_type)
                .and_then(|mut program| {
                    let scoping = strip_types(&allocator, id.path(), unused_imports, &mut program)?;
                    Ok(module_references(&program, &scoping))
                })
                .map_err(|errors| ModuleError::from_diagnostics(id, &text, errors))?;
            let dependencies = references
                .specifiers
                .iter()
                .map(|specifier| Dependency {
                    target: resolver.resolve(id, specifier),
                    specifier: specifier.clone(),
                })
                .collect();
            ModuleContent::Script(Script {
                source_type,
                unused_imports,
                dependencies,
                references,
            })
        }
        Some(ModuleFormat::Json) => ModuleContent::Json,
        None => return Err(ModuleError::new(id, "has no known module format")),
    };
    Ok(GraphModule { text, content })
}
