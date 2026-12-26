use std::path::Path;

use oxc::allocator::{Allocator, TakeIn};
use oxc::ast::ast::{Expression, Program};
use oxc::ast_visit::{VisitJsMut, walk_js_mut};
use oxc::codegen::{Codegen, CodegenOptions};

pub struct PrintableTypeScript<'a>(Program<'a>);

pub struct PrintedModule {
    pub code: String,
    pub map: String,
}

impl<'a> PrintableTypeScript<'a> {
    pub fn without_casts(allocator: &'a Allocator, mut program: Program<'a>) -> Self {
        CastEraser { allocator }.visit_program(&mut program);
        Self(program)
    }

    pub fn print(&self, path: &Path) -> PrintedModule {
        let printed = Codegen::new()
            .with_options(CodegenOptions {
                source_map_path: Some(path.into()),
                ..CodegenOptions::default()
            })
            .build(&self.0);
        let map = printed.map.expect("a source map path gives a map");
        PrintedModule {
            code: printed.code,
            map: map.to_json_string(),
        }
    }
}

struct CastEraser<'a> {
    allocator: &'a Allocator,
}

impl<'a> VisitJsMut<'a> for CastEraser<'a> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        walk_js_mut::walk_expression(self, expression);
        let inner = match expression {
            Expression::TSAsExpression(cast) => &mut cast.expression,
            Expression::TSSatisfiesExpression(cast) => &mut cast.expression,
            Expression::TSTypeAssertion(cast) => &mut cast.expression,
            _ => return,
        };
        *expression = inner.take_in(&self.allocator);
    }
}
