use oxc::allocator::Allocator;
use oxc::ast::ast::{Expression, Program, Statement};
use oxc::codegen::{Codegen, CodegenOptions, CommentOptions, Context, Gen};
use oxc::diagnostics::OxcDiagnostic;
use oxc::parser::{ParseOptions, Source};
use oxc::span::SourceType;

pub fn parse<'a>(
    allocator: &'a Allocator,
    text: &'a str,
    source_type: SourceType,
) -> Result<Program<'a>, Vec<OxcDiagnostic>> {
    let options = ParseOptions {
        preserve_parens: false,
        ..ParseOptions::default()
    };
    let parsed = Source::from_str(text, source_type, allocator).parse_with_options(options);
    let diagnostics: Vec<_> = parsed.diagnostics.into_iter().collect();
    if diagnostics.is_empty() {
        Ok(parsed.program)
    } else {
        Err(diagnostics)
    }
}

fn without_comments() -> CodegenOptions {
    CodegenOptions {
        comments: CommentOptions::disabled(),
        ..CodegenOptions::default()
    }
}

pub fn print(program: &Program<'_>) -> String {
    Codegen::new()
        .with_options(without_comments())
        .build(program)
        .code
}

pub fn print_expression(expression: &Expression<'_>) -> String {
    let mut codegen = Codegen::new().with_options(without_comments());
    codegen.print_expression(expression);
    codegen.into_source_text()
}

pub fn print_statement(statement: &Statement<'_>) -> String {
    let mut codegen = Codegen::new().with_options(without_comments());
    statement.print(&mut codegen, Context::empty());
    codegen.into_source_text()
}
