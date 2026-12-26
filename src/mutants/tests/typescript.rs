use std::path::Path;

use oxc::allocator::{Allocator, TakeIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{VisitJsMut, walk_js_mut};
use oxc::span::SPAN;

use crate::mutants::instrument::{baseline_build, mutant_build};
use crate::mutants::source;
use crate::mutants::tests::reshaping::equal_as_printed;
use crate::mutants::tests::sources::{parse, sites, try_parse};
use crate::mutants::typescript::PrintableTypeScript;

fn printed(text: &str) -> String {
    let arena = Allocator::default();
    let program = parse(&arena, text);
    print(&arena, program)
}

fn print<'a>(arena: &'a Allocator, program: Program<'a>) -> String {
    PrintableTypeScript::without_casts(arena, program)
        .print(Path::new("module.ts"))
        .code
}

fn parses_to(printed: &str, expected: &Program<'_>) -> Result<(), String> {
    let arena = Allocator::default();
    let reparsed = try_parse(&arena, printed)?;
    let expected_text = source::print(expected);
    let expected = parse(&arena, arena.alloc_str(&expected_text));
    if equal_as_printed(&reparsed, &expected) {
        Ok(())
    } else {
        Err(format!("another program: {printed}"))
    }
}

#[test]
fn the_text_after_a_cast_stays_outside_the_type() {
    for (source, meaning) in [
        ("(c as Foo) & d;", "c & d;"),
        ("a == (c as Foo) & d;", "(a == c) & d;"),
        ("a === (c as Foo) | d;", "(a === c) | d;"),
        ("a & (c as Foo) & d;", "(a & c) & d;"),
        ("a != (c satisfies Foo) & d;", "(a != c) & d;"),
        ("(c as Foo) < d;", "c < d;"),
        ("(c satisfies Foo) < d;", "c < d;"),
        ("(c as Foo)[0];", "c[0];"),
        ("(<Foo>c)[0];", "c[0];"),
        ("(c as unknown as Foo) < d;", "c < d;"),
        ("(a?.b as Foo).c;", "(a?.b).c;"),
        ("(-c as number) ** 2;", "(-c) ** 2;"),
        ("((a, b) as Foo).c;", "(a, b).c;"),
        ("new (f() as Foo)();", "new (f())();"),
        ("x = () => ({} as Foo);", "x = () => ({});"),
        ("({} as Foo).x;", "({}).x;"),
        (
            "export default (function () {} as Foo);",
            "export default (function () {});",
        ),
    ] {
        let arena = Allocator::default();
        let result = parses_to(&printed(source), &parse(&arena, meaning));
        assert_eq!(result, Ok(()), "{source}");
    }
}

#[test]
fn a_comment_that_selects_the_jsx_factory_stays_at_the_start() {
    let printed = printed("/** @jsxImportSource preact */\nimport { a } from './a';\n");
    assert!(printed.starts_with("/** @jsxImportSource preact */\n"));
}

struct OperandCaster<'a> {
    arena: &'a Allocator,
    builder: AstBuilder<'a>,
    casts: usize,
}

impl<'a> OperandCaster<'a> {
    fn cast(&mut self, operand: &mut Expression<'a>) {
        let inner = operand.take_in(&self.arena);
        let unknown = TSType::new_ts_unknown_keyword(SPAN, &self.builder);
        *operand = Expression::new_ts_as_expression(SPAN, inner, unknown, &self.builder);
        self.casts += 1;
    }
}

impl<'a> VisitJsMut<'a> for OperandCaster<'a> {
    fn visit_binary_expression(&mut self, binary: &mut BinaryExpression<'a>) {
        walk_js_mut::walk_binary_expression(self, binary);
        self.cast(&mut binary.left);
        self.cast(&mut binary.right);
    }
}

pub fn differences_after_operand_casts(text: &str) -> (usize, Vec<String>) {
    let arena = Allocator::default();
    let mut program = parse(&arena, text);
    let builder = AstBuilder::from_program(&arena, &program);
    let mut caster = OperandCaster {
        arena: &arena,
        builder,
        casts: 0,
    };
    caster.visit_program(&mut program);
    let casts = caster.casts;
    let meaning = Allocator::default();
    let expected = printed(text);
    let result = parses_to(&print(&arena, program), &parse(&meaning, &expected));
    (casts, result.err().into_iter().collect())
}

pub fn differences_with_comments(text: &str) -> (usize, Vec<String>) {
    let arena = Allocator::default();
    let original = parse(&arena, text);
    let table = sites(&arena, &original);
    let builds = [
        mutant_build(&arena, &original, &table),
        baseline_build(&arena, &original, &table),
    ];
    let count = builds.len();
    let failures = builds
        .into_iter()
        .filter_map(|build| {
            let without_comments = printed(&source::print(&build));
            let scratch = Allocator::default();
            let expected = parse(&scratch, &without_comments);
            parses_to(&print(&arena, build), &expected).err()
        })
        .collect();
    (count, failures)
}
