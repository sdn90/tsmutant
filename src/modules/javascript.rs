use std::path::Path;

use oxc::allocator::Allocator;
use oxc::ast::ast::{Directive, Program, StringLiteral};
use oxc::ast::builder::AstBuilder;
use oxc::codegen::{Codegen, CodegenOptions, CommentOptions};
use oxc::diagnostics::{OxcDiagnostic, Severity};
use oxc::semantic::{Scoping, SemanticBuilder};
use oxc::span::SPAN;
use oxc::transformer::{TransformOptions, Transformer};
use oxc::transformer_plugins::{
    ModuleRunnerTransform, ReplaceGlobalDefines, ReplaceGlobalDefinesConfig,
};
use oxc_sourcemap::SourceMap;
use url::Url;

use crate::modules::manifest::ModuleId;

const STRICT: &str = "use strict";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnusedImports {
    Keep,
    Remove,
}

pub fn strip_types<'a>(
    allocator: &'a Allocator,
    path: &Path,
    unused_imports: UnusedImports,
    program: &mut Program<'a>,
) -> Result<Scoping, Vec<OxcDiagnostic>> {
    let analysed = SemanticBuilder::new_compiler()
        .with_enum_eval(true)
        .with_excess_capacity(1.0)
        .build(program);
    fail_on_errors(analysed.diagnostics)?;
    let mut options = TransformOptions::default();
    options.typescript.only_remove_type_imports = unused_imports == UnusedImports::Keep;
    let transformed = Transformer::new(allocator, path, &options)
        .build_with_scoping(analysed.semantic.into_scoping(), program);
    fail_on_errors(transformed.diagnostics)?;
    Ok(transformed.scoping)
}

pub fn apply_defines<'a>(
    allocator: &'a Allocator,
    defines: &ReplaceGlobalDefinesConfig,
    program: &mut Program<'a>,
    scoping: Scoping,
) -> Scoping {
    ReplaceGlobalDefines::new(allocator, defines.clone())
        .build(scoping, program)
        .scoping
}

fn fail_on_errors(
    diagnostics: impl IntoIterator<Item = OxcDiagnostic>,
) -> Result<(), Vec<OxcDiagnostic>> {
    let errors: Vec<_> = diagnostics
        .into_iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

pub fn module_runner_body<'a>(
    allocator: &'a Allocator,
    module: &ModuleId,
    mut program: Program<'a>,
    scoping: Scoping,
) -> String {
    ModuleRunnerTransform::new().transform(allocator, &mut program, scoping);
    program.hashbang = None;
    make_strict(allocator, &mut program);
    let printed = Codegen::new()
        .with_options(CodegenOptions {
            source_map_path: Some(module.path().into()),
            comments: CommentOptions::disabled(),
            ..CodegenOptions::default()
        })
        .build(&program);
    let url = file_url(module);
    let mut map = printed.map.expect("a source map path gives a map");
    map.set_sources([Some(url.as_str())]);
    with_source_comments(printed.code, &url, &map.to_data_url())
}

fn make_strict<'a>(allocator: &'a Allocator, program: &mut Program<'a>) {
    if program
        .directives
        .iter()
        .any(|directive| directive.directive == STRICT)
    {
        return;
    }
    let builder = AstBuilder::from_program(allocator, program);
    let expression = StringLiteral::new(SPAN, STRICT, None, &builder);
    let directive = Directive::new(SPAN, expression, STRICT, &builder);
    program.directives.insert(0, directive);
}

pub fn json_module_body(module: &ModuleId, text: &str) -> Result<String, serde_json::Error> {
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str::<serde::de::IgnoredAny>(text)?;
    let literal = serde_json::to_string(text)?;
    let code = format!(
        "\"{STRICT}\";\n\
         Object.defineProperty(__vite_ssr_exports__, \"default\", \
         {{ enumerable: true, configurable: true, value: JSON.parse({literal}) }});\n"
    );
    let url = file_url(module);
    let mut map = SourceMap::default();
    map.set_sources([Some(url.as_str())]);
    map.set_source_contents(vec![Some(text)]);
    Ok(with_source_comments(code, &url, &map.to_data_url()))
}

fn file_url(module: &ModuleId) -> Url {
    Url::from_file_path(module.path()).expect("a module path is absolute")
}

fn with_source_comments(mut code: String, url: &Url, map_url: &str) -> String {
    if !code.ends_with('\n') {
        code.push('\n');
    }
    code + &format!("//# sourceURL={url}\n//# sourceMappingURL={map_url}\n")
}
