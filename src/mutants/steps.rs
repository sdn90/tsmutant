use oxc::allocator::{Allocator, TakeIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{VisitJsMut, walk_js_mut};

use crate::mutants::switch;

pub fn count_loop_steps<'a>(allocator: &'a Allocator, program: &mut Program<'a>) {
    let builder = AstBuilder::from_program(allocator, program);
    StepCounter { allocator, builder }.visit_program(program);
}

pub fn remove_loop_steps<'a>(allocator: &'a Allocator, program: &mut Program<'a>) {
    StepRemover { allocator }.visit_program(program);
}

fn loop_body_mut<'s, 'a>(statement: &'s mut Statement<'a>) -> Option<&'s mut Statement<'a>> {
    match statement {
        Statement::ForStatement(each) => Some(&mut each.body),
        Statement::ForInStatement(each) => Some(&mut each.body),
        Statement::ForOfStatement(each) => Some(&mut each.body),
        Statement::WhileStatement(each) => Some(&mut each.body),
        Statement::DoWhileStatement(each) => Some(&mut each.body),
        _ => None,
    }
}

struct StepCounter<'a> {
    allocator: &'a Allocator,
    builder: AstBuilder<'a>,
}

impl<'a> VisitJsMut<'a> for StepCounter<'a> {
    fn visit_statement(&mut self, statement: &mut Statement<'a>) {
        walk_js_mut::walk_statement(self, statement);
        match loop_body_mut(statement) {
            Some(Statement::BlockStatement(block)) => {
                let step = switch::count_step(None, &self.builder);
                block.body.insert(0, step);
            }
            Some(body) => {
                let only = body.take_in(&self.allocator);
                *body = switch::count_step(Some(only), &self.builder);
            }
            None => {}
        }
    }
}

struct StepRemover<'a> {
    allocator: &'a Allocator,
}

impl<'a> VisitJsMut<'a> for StepRemover<'a> {
    fn visit_statement(&mut self, statement: &mut Statement<'a>) {
        match loop_body_mut(statement) {
            Some(Statement::BlockStatement(block)) => {
                if block.body.first().is_some_and(switch::is_step) {
                    block.body.remove(0);
                }
            }
            Some(body) if switch::is_step(body) => {
                let Statement::IfStatement(step) = body.take_in(&self.allocator) else {
                    unreachable!("a step is an if statement")
                };
                let only = step.unbox().alternate;
                *body = only.expect("a step without a block holds the loop body");
            }
            _ => {}
        }
        walk_js_mut::walk_statement(self, statement);
    }
}
