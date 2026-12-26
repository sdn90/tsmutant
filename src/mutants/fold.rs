use std::num::NonZeroU32;

use oxc::allocator::{Allocator, ArenaVec, CloneIn, TakeIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{VisitJsMut, walk_js_mut};
use oxc::span::SPAN;

use crate::mutants::id::MutantId;
use crate::mutants::{steps, switch};

pub fn fold<'a>(
    allocator: &'a Allocator,
    mutant_build: &Program<'a>,
    active: Option<MutantId>,
) -> Program<'a> {
    let mut program = mutant_build.clone_in(allocator);
    steps::remove_loop_steps(allocator, &mut program);
    let builder = AstBuilder::from_program(allocator, &program);
    Fold {
        allocator,
        builder,
        active,
    }
    .visit_program(&mut program);
    program
}

struct Fold<'a> {
    allocator: &'a Allocator,
    builder: AstBuilder<'a>,
    active: Option<MutantId>,
}

fn compared_mutant(test: &Expression<'_>, operator: BinaryOperator) -> Option<MutantId> {
    let Expression::BinaryExpression(test) = test else {
        return None;
    };
    let Expression::NumericLiteral(id) = &test.right else {
        return None;
    };
    (switch::is_field(&test.left, switch::ACTIVE) && test.operator == operator)
        .then(|| MutantId(NonZeroU32::new(id.value as u32).expect("a mutant id is not zero")))
}

fn guarded<'e, 'a>(statement: &'e mut Statement<'a>) -> Option<(MutantId, &'e mut Statement<'a>)> {
    let Statement::IfStatement(guard) = statement else {
        return None;
    };
    let id = compared_mutant(&guard.test, BinaryOperator::StrictInequality)?;
    Some((id, &mut guard.consequent))
}

impl<'a> Fold<'a> {
    fn guarded_body(&self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        let [only] = statements.as_mut_slice() else {
            return;
        };
        let Some((id, Statement::BlockStatement(original))) = guarded(only) else {
            return;
        };
        let original = original.body.take_in(&self.allocator);
        *statements = if self.active == Some(id) {
            ArenaVec::new_in(&self.allocator)
        } else {
            original
        };
    }

    fn guarded_statement(&self, statement: &mut Statement<'a>) {
        let Statement::BlockStatement(block) = statement else {
            return;
        };
        let [only] = block.body.as_mut_slice() else {
            return;
        };
        let Some((id, original)) = guarded(only) else {
            return;
        };
        if matches!(original, Statement::BlockStatement(_)) {
            return;
        }
        *statement = if self.active == Some(id) {
            Statement::new_empty_statement(SPAN, &self.builder)
        } else {
            original.take_in(&self.allocator)
        };
    }

    fn guarded_function(&self, statements: &mut ArenaVec<'a, Statement<'a>>) {
        let Some(Statement::IfStatement(guard)) = statements.first() else {
            return;
        };
        let Some(id) = compared_mutant(&guard.test, BinaryOperator::StrictEquality) else {
            return;
        };
        if self.active == Some(id) {
            statements.clear();
        } else {
            statements.remove(0);
        }
    }
}

impl<'a> VisitJsMut<'a> for Fold<'a> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        while let Expression::ConditionalExpression(choice) = expression
            && let Some(id) = compared_mutant(&choice.test, BinaryOperator::StrictEquality)
        {
            let arm = if self.active == Some(id) {
                &mut choice.consequent
            } else {
                &mut choice.alternate
            };
            *expression = arm.take_in(&self.allocator);
        }
        walk_js_mut::walk_expression(self, expression);
    }

    fn visit_function_body(&mut self, body: &mut FunctionBody<'a>) {
        self.guarded_function(&mut body.statements);
        walk_js_mut::walk_function_body(self, body);
    }

    fn visit_block_statement(&mut self, block: &mut BlockStatement<'a>) {
        self.guarded_body(&mut block.body);
        walk_js_mut::walk_block_statement(self, block);
    }

    fn visit_statement(&mut self, statement: &mut Statement<'a>) {
        self.guarded_statement(statement);
        walk_js_mut::walk_statement(self, statement);
    }

    fn visit_switch_case(&mut self, case: &mut SwitchCase<'a>) {
        self.guarded_body(&mut case.consequent);
        walk_js_mut::walk_switch_case(self, case);
    }

    fn visit_for_statement(&mut self, statement: &mut ForStatement<'a>) {
        let switched = statement
            .test
            .as_ref()
            .and_then(|test| compared_mutant(test, BinaryOperator::StrictInequality));
        if let Some(id) = switched {
            statement.test = (self.active == Some(id))
                .then(|| Expression::new_boolean_literal(SPAN, false, &self.builder));
        }
        walk_js_mut::walk_for_statement(self, statement);
    }
}
