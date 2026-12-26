use std::num::NonZeroU32;

use oxc::allocator::Allocator;
use oxc::ast::ast::Program;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;

use crate::mutants::collect::collect_sites;
use crate::mutants::id::MutantId;
use crate::mutants::site::{Mutant, SiteKind, SiteTable};
use crate::mutants::source;

pub const FIRST: MutantId = MutantId(NonZeroU32::MIN);

pub fn parse<'a>(allocator: &'a Allocator, text: &'a str) -> Program<'a> {
    try_parse(allocator, text).unwrap_or_else(|error| panic!("{error}\n{text}"))
}

pub fn try_parse<'a>(allocator: &'a Allocator, text: &'a str) -> Result<Program<'a>, String> {
    source::parse(allocator, text, SourceType::ts())
        .map_err(|diagnostics| format!("{diagnostics:?}"))
}

pub fn parse_as<'a>(allocator: &'a Allocator, text: &'a str, module: bool) -> Program<'a> {
    let source_type = SourceType::ts().with_module(module).with_script(!module);
    source::parse(allocator, text, source_type)
        .unwrap_or_else(|diagnostics| panic!("{diagnostics:?}\n{text}"))
}

pub fn early_errors(program: &Program<'_>) -> Vec<String> {
    let built = SemanticBuilder::new_compiler().build(program);
    built
        .diagnostics
        .into_iter()
        .map(|diagnostic| diagnostic.to_string())
        .collect()
}

pub fn sites<'a>(allocator: &'a Allocator, program: &Program<'a>) -> SiteTable<'a> {
    collect_sites(allocator, program, FIRST)
}

pub fn text_mutant(text: &str, mutant: &Mutant) -> String {
    let (start, end) = (mutant.span.start as usize, mutant.span.end as usize);
    let replacement = &mutant.replacement;
    if matches!(mutant.site, SiteKind::Removal(_)) || replacement.starts_with(';') {
        format!("{}{replacement}{}", &text[..start], &text[end..])
    } else {
        format!("{}({replacement}){}", &text[..start], &text[end..])
    }
}
