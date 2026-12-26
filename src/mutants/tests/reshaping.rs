use oxc::allocator::{Allocator, ArenaVec, CloneIn, TakeIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{VisitJsMut, walk_js_mut};
use oxc::span::{ContentEq, SPAN};

pub fn equal_as_printed<'a>(left: &Program<'a>, right: &Program<'a>) -> bool {
    let arena = Allocator::default();
    canonical(&arena, left).content_eq(&canonical(&arena, right))
}

fn canonical<'a>(arena: &'a Allocator, program: &Program<'a>) -> Program<'a> {
    let mut program = program.clone_in(arena);
    let builder = AstBuilder::from_program(arena, &program);
    Canonicalize { arena, builder }.visit_program(&mut program);
    program
}

struct Canonicalize<'a> {
    arena: &'a Allocator,
    builder: AstBuilder<'a>,
}

impl<'a> Canonicalize<'a> {
    fn operands(
        &self,
        expression: Expression<'a>,
        operator: LogicalOperator,
        found: &mut Vec<Expression<'a>>,
    ) {
        match expression {
            Expression::LogicalExpression(logical) if logical.operator == operator => {
                let logical = logical.unbox();
                self.operands(logical.left, operator, found);
                self.operands(logical.right, operator, found);
            }
            operand => found.push(operand),
        }
    }
}

impl<'a> VisitJsMut<'a> for Canonicalize<'a> {
    fn visit_object_property(&mut self, property: &mut ObjectProperty<'a>) {
        property.shorthand = false;
        walk_js_mut::walk_object_property(self, property);
    }

    fn visit_call_expression(&mut self, call: &mut CallExpression<'a>) {
        call.pure = false;
        walk_js_mut::walk_call_expression(self, call);
    }

    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        walk_js_mut::walk_expression(self, expression);
        match expression {
            Expression::LogicalExpression(logical) => {
                let operator = logical.operator;
                let mut operands = vec![];
                self.operands(expression.take_in(&self.arena), operator, &mut operands);
                let rebuilt = operands.into_iter().reduce(|left, right| {
                    Expression::new_logical_expression(SPAN, left, operator, right, &self.builder)
                });
                *expression = rebuilt.expect("a logical expression has operands");
            }
            Expression::SequenceExpression(sequence) => {
                let mut flat = ArenaVec::new_in(&self.arena);
                for part in sequence.expressions.take_in(&self.arena) {
                    match part {
                        Expression::SequenceExpression(inner) => {
                            flat.extend(inner.unbox().expressions);
                        }
                        part => flat.push(part),
                    }
                }
                sequence.expressions = flat;
            }
            _ => {}
        }
    }
}
