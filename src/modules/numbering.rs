use std::collections::BTreeMap;
use std::num::NonZeroU32;

use oxc::allocator::Allocator;
use oxc::span::SourceType;
use rayon::prelude::*;

use crate::modules::discovery::SourceFiles;
use crate::modules::error::{BuildError, ModuleError, all_or_errors};
use crate::modules::graph::read_module;
use crate::modules::manifest::{ModuleId, MutantRange, MutantRecord};
use crate::mutants::collect::collect_sites;
use crate::mutants::id::MutantId;
use crate::mutants::site::Mutant;
use crate::mutants::source;
use crate::mutants::switch::is_name_taken;

pub struct MutatedSource<'t> {
    pub source_type: SourceType,
    pub text: &'t str,
}

pub struct NumberedMutants {
    pub ranges: BTreeMap<ModuleId, MutantRange>,
    pub records: Vec<MutantRecord>,
    pub modules_using_switch_name: Vec<ModuleId>,
}

pub fn list_mutants(files: &SourceFiles) -> Result<Vec<MutantRecord>, BuildError> {
    let texts = files
        .mutated
        .par_iter()
        .map(|(id, _)| read_module(id))
        .collect();
    let texts = all_or_errors(texts)?;
    let sources = files
        .mutated
        .iter()
        .zip(&texts)
        .map(|((id, &source_type), text)| (id.clone(), MutatedSource { source_type, text }))
        .collect();
    Ok(number_mutants(&sources)?.records)
}

pub fn number_mutants(
    sources: &BTreeMap<ModuleId, MutatedSource<'_>>,
) -> Result<NumberedMutants, BuildError> {
    let collected = sources
        .par_iter()
        .map(|(id, source)| Ok((id, mutants_of(id, source)?)))
        .collect();
    let mut numbered = NumberedMutants {
        ranges: BTreeMap::new(),
        records: vec![],
        modules_using_switch_name: vec![],
    };
    let mut first = NonZeroU32::MIN;
    for (module, mutated) in all_or_errors(collected)? {
        let mutants = match mutated {
            MutatedModule::UsesSwitchName => {
                numbered.modules_using_switch_name.push(module.clone());
                continue;
            }
            MutatedModule::Sites(mutants) => mutants,
        };
        let count = u32::try_from(mutants.len()).expect("a module has fewer than 2^32 mutants");
        let Some(count) = NonZeroU32::new(count) else {
            continue;
        };
        numbered
            .ranges
            .insert(module.clone(), MutantRange { first, count });
        for mutant in mutants {
            let before = mutant.id.0.get() - 1;
            numbered.records.push(MutantRecord {
                id: number_after(first, before),
                module: module.clone(),
                mutator: mutant.mutator.to_string(),
                start_byte: mutant.span.start,
                end_byte: mutant.span.end,
                replacement: mutant.replacement,
            });
        }
        first = number_after(first, count.get());
    }
    Ok(numbered)
}

fn number_after(first: NonZeroU32, count: u32) -> NonZeroU32 {
    first
        .checked_add(count)
        .expect("a project has fewer than 2^32 mutants")
}

enum MutatedModule {
    UsesSwitchName,
    Sites(Vec<Mutant>),
}

fn mutants_of(id: &ModuleId, source: &MutatedSource<'_>) -> Result<MutatedModule, ModuleError> {
    let allocator = Allocator::default();
    let program = source::parse(&allocator, source.text, source.source_type)
        .map_err(|errors| ModuleError::from_diagnostics(id, source.text, errors))?;
    if is_name_taken(&program) {
        return Ok(MutatedModule::UsesSwitchName);
    }
    let sites = collect_sites(&allocator, &program, MutantId(NonZeroU32::MIN));
    Ok(MutatedModule::Sites(sites.mutants))
}
