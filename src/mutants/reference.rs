use oxc::allocator::{Allocator, CloneIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{VisitJsMut, walk_js_mut};
use oxc::span::{GetSpan, Span};

use crate::mutants::id::MutantId;
use crate::mutants::site::{RemovalKind, SiteTable};

enum Edit<'a> {
    Replace(Span, Expression<'a>),
    Remove(RemovalKind, Span),
}

pub fn reference_mutant<'a>(
    allocator: &'a Allocator,
    program: &Program<'a>,
    sites: &SiteTable<'a>,
    id: MutantId,
) -> Option<Program<'a>> {
    let edit = find_edit(allocator, sites, id)?;
    let mut program = program.clone_in(allocator);
    let builder = AstBuilder::from_program(allocator, &program);
    let mut editor = Editor {
        builder,
        pending: Some(edit),
    };
    editor.visit_program(&mut program);
    editor.pending.is_none().then_some(program)
}

fn find_edit<'a>(
    allocator: &'a Allocator,
    sites: &SiteTable<'a>,
    id: MutantId,
) -> Option<Edit<'a>> {
    let replaced = sites
        .expressions
        .values()
        .flatten()
        .find(|mutant| mutant.id == id);
    if let Some(mutant) = replaced {
        return Some(Edit::Replace(
            mutant.node,
            mutant.replacement.clone_in(allocator),
        ));
    }
    let (&(kind, span), _) = sites.removals.iter().find(|&(_, &removed)| removed == id)?;
    Some(Edit::Remove(kind, span))
}

struct Editor<'a> {
    builder: AstBuilder<'a>,
    pending: Option<Edit<'a>>,
}

impl Editor<'_> {
    fn takes_removal(&mut self, kind: RemovalKind, span: Span) -> bool {
        let found = matches!(self.pending, Some(Edit::Remove(k, s)) if k == kind && s == span);
        if found {
            self.pending = None;
        }
        found
    }
}

impl<'a> VisitJsMut<'a> for Editor<'a> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        match self.pending.take() {
            Some(Edit::Replace(span, replacement)) if span == expression.span() => {
                *expression = replacement;
            }
            pending => {
                self.pending = pending;
                walk_js_mut::walk_expression(self, expression);
            }
        }
    }

    fn visit_function_body(&mut self, body: &mut FunctionBody<'a>) {
        if self.takes_removal(RemovalKind::FunctionBody, body.span) {
            body.statements.clear();
        }
        walk_js_mut::walk_function_body(self, body);
    }

    fn visit_block_statement(&mut self, block: &mut BlockStatement<'a>) {
        if self.takes_removal(RemovalKind::Block, block.span) {
            block.body.clear();
        }
        walk_js_mut::walk_block_statement(self, block);
    }

    fn visit_statement(&mut self, statement: &mut Statement<'a>) {
        if self.takes_removal(RemovalKind::Statement, statement.span()) {
            *statement = Statement::new_empty_statement(statement.span(), &self.builder);
        }
        walk_js_mut::walk_statement(self, statement);
    }

    fn visit_switch_case(&mut self, case: &mut SwitchCase<'a>) {
        if self.takes_removal(RemovalKind::CaseBody, case.span) {
            case.consequent.clear();
        }
        walk_js_mut::walk_switch_case(self, case);
    }

    fn visit_for_statement(&mut self, statement: &mut ForStatement<'a>) {
        if self.takes_removal(RemovalKind::AbsentLoopTest, statement.span) {
            let never = Expression::new_boolean_literal(statement.span, false, &self.builder);
            statement.test = Some(never);
        }
        walk_js_mut::walk_for_statement(self, statement);
    }
}
