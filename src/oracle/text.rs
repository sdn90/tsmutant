use std::collections::BTreeMap;
use std::fs;
use std::num::NonZeroU32;

use oxc::allocator::Allocator;
use oxc::span::SourceType;

use crate::modules::discovery::SourceFiles;
use crate::modules::manifest::{ModuleId, MutantRecord};
use crate::mutants::collect::collect_sites;
use crate::mutants::id::MutantId;
use crate::mutants::reference::reference_mutant;
use crate::mutants::source;
use crate::oracle::error::OracleError;

pub struct MutatedModules(BTreeMap<ModuleId, MutatedModule>);

struct MutatedModule {
    source_type: SourceType,
    text: String,
    first: NonZeroU32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Unparsable(pub String);

impl MutatedModules {
    pub fn read(files: &SourceFiles, mutants: &[MutantRecord]) -> Result<Self, OracleError> {
        let mut modules = BTreeMap::new();
        for mutant in mutants {
            if modules.contains_key(&mutant.module) {
                continue;
            }
            let path = mutant.module.path();
            let module = MutatedModule {
                source_type: files.mutated[&mutant.module],
                text: fs::read_to_string(path).map_err(|error| OracleError::file(path, error))?,
                first: mutant.id,
            };
            modules.insert(mutant.module.clone(), module);
        }
        Ok(Self(modules))
    }

    pub fn mutant_text(&self, mutant: &MutantRecord) -> Result<String, Unparsable> {
        let module = &self.0[&mutant.module];
        let allocator = Allocator::default();
        let program = source::parse(&allocator, &module.text, module.source_type)
            .expect("a module with numbered mutants parses");
        let sites = collect_sites(&allocator, &program, MutantId(module.first));
        let mutated = reference_mutant(&allocator, &program, &sites, MutantId(mutant.id))
            .expect("a numbered mutant has a site in its module");
        let text = source::print(&mutated);
        parse_check(&text, module.source_type)?;
        Ok(text)
    }

    pub fn reprinted_text(&self, module: &ModuleId) -> String {
        let module = &self.0[module];
        let allocator = Allocator::default();
        let program = source::parse(&allocator, &module.text, module.source_type)
            .expect("a module with numbered mutants parses");
        source::print(&program)
    }
}

pub fn parse_check(text: &str, source_type: SourceType) -> Result<(), Unparsable> {
    let allocator = Allocator::default();
    match source::parse(&allocator, text, source_type) {
        Ok(_) => Ok(()),
        Err(diagnostics) => {
            let reasons: Vec<_> = diagnostics.iter().map(ToString::to_string).collect();
            Err(Unparsable(reasons.join("\n")))
        }
    }
}
