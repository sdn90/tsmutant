use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use oxc::allocator::Allocator;
use oxc::ast::ast::Program;
use oxc::span::SourceType;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::modules::discovery::{SourceFiles, scripts_below};
use crate::modules::error::{BuildError, ModuleError, all_or_errors};
use crate::modules::format::ModuleFormat;
use crate::modules::graph::read_module;
use crate::modules::manifest::{ModuleId, MutantRange, MutantRecord};
use crate::modules::numbering::{MutatedSource, number_mutants};
use crate::modules::output::StagedOutput;
use crate::modules::project::ProjectRoot;

use crate::mutants::collect::collect_sites;
use crate::mutants::id::MutantId;
use crate::mutants::instrument::{baseline_build, mutant_build};
use crate::mutants::site::SiteTable;
use crate::mutants::source;
use crate::mutants::typescript::PrintableTypeScript;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentedSource {
    pub root: PathBuf,
    pub modules: Vec<InstrumentedModule>,
    pub unparsed_modules: Vec<ModuleId>,
    pub modules_using_switch_name: Vec<ModuleId>,
    pub mutants: Vec<MutantRecord>,
}

#[derive(Serialize, Deserialize)]
pub struct InstrumentedModule {
    pub id: ModuleId,
    pub baseline: ModuleText,
    pub mutant: ModuleText,
    pub mutants: Option<MutantRange>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ModuleText {
    pub code: String,
    pub map: String,
}

struct ScriptText {
    source_type: SourceType,
    text: String,
}

pub fn write_instrumented_source(
    root: &ProjectRoot,
    files: &SourceFiles,
    directory: &Path,
) -> Result<InstrumentedSource, BuildError> {
    let output = StagedOutput::create(directory)?;
    let (scripts, unparsed_modules) = read_scripts(root, files, directory)?;
    let mutated = files
        .mutated
        .keys()
        .map(|id| {
            let ScriptText { source_type, text } = &scripts[id];
            let source_type = *source_type;
            (id.clone(), MutatedSource { source_type, text })
        })
        .collect();
    let numbered = number_mutants(&mutated)?;
    let modules = scripts
        .iter()
        .collect::<Vec<_>>()
        .into_par_iter()
        .enumerate()
        .map(|(index, (id, script))| {
            let mutants = numbered.ranges.get(id).copied();
            write_module(&output, index, id, script, mutants)
        })
        .collect::<Result<_, _>>()?;
    let instrumented = InstrumentedSource {
        root: root.path().into(),
        modules,
        unparsed_modules,
        modules_using_switch_name: numbered.modules_using_switch_name,
        mutants: numbered.records,
    };
    output.finish(&instrumented)?;
    Ok(instrumented)
}

fn read_scripts(
    root: &ProjectRoot,
    files: &SourceFiles,
    directory: &Path,
) -> Result<(BTreeMap<ModuleId, ScriptText>, Vec<ModuleId>), BuildError> {
    let mut found = scripts_below(root, directory)?;
    found.extend(files.mutated.clone());
    for id in &files.tests {
        if let Some(ModuleFormat::Script(source_type)) = ModuleFormat::of(id.path()) {
            found.insert(id.clone(), source_type);
        }
    }
    let read: Vec<_> = found
        .into_par_iter()
        .map(|(id, source_type)| {
            let script = read_script(&id, source_type);
            (id, script)
        })
        .collect();
    let mut scripts = BTreeMap::new();
    let mut unparsed = vec![];
    let mut errors = vec![];
    for (id, script) in read {
        match script {
            Ok(script) => {
                scripts.insert(id, script);
            }
            Err(error) if files.has(id.path()) => errors.push(Err(error)),
            Err(_) => unparsed.push(id),
        }
    }
    all_or_errors::<()>(errors)?;
    Ok((scripts, unparsed))
}

fn read_script(id: &ModuleId, source_type: SourceType) -> Result<ScriptText, ModuleError> {
    let text = read_module(id)?;
    parse(&Allocator::default(), id, &text, source_type)?;
    Ok(ScriptText { source_type, text })
}

fn parse<'a>(
    allocator: &'a Allocator,
    id: &ModuleId,
    text: &'a str,
    source_type: SourceType,
) -> Result<Program<'a>, ModuleError> {
    source::parse(allocator, text, source_type)
        .map_err(|errors| ModuleError::from_diagnostics(id, text, errors))
}

fn write_module(
    output: &StagedOutput<InstrumentedSource>,
    index: usize,
    id: &ModuleId,
    ScriptText { source_type, text }: &ScriptText,
    mutants: Option<MutantRange>,
) -> Result<InstrumentedModule, BuildError> {
    let allocator = Allocator::default();
    let original = parse(&allocator, id, text, *source_type)
        .map_err(|error| BuildError::Modules(vec![error]))?;
    let write = |build: &str, program| {
        let printed = PrintableTypeScript::without_casts(&allocator, program).print(id.path());
        let text = ModuleText {
            code: format!("modules/{index}.{build}.txt"),
            map: format!("modules/{index}.{build}.map"),
        };
        output.write(&text.code, &printed.code)?;
        output.write(&text.map, &printed.map)?;
        Ok::<_, BuildError>(text)
    };
    let (baseline, mutant) = if let Some(range) = mutants {
        let sites = collect_sites(&allocator, &original, MutantId(range.first));
        (
            write("baseline", baseline_build(&allocator, &original, &sites))?,
            write("mutant", mutant_build(&allocator, &original, &sites))?,
        )
    } else {
        let without_mutants = mutant_build(&allocator, &original, &SiteTable::default());
        let shared = write("baseline", without_mutants)?;
        (shared.clone(), shared)
    };
    Ok(InstrumentedModule {
        id: id.clone(),
        baseline,
        mutant,
        mutants,
    })
}
