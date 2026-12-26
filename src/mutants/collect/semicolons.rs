use oxc::ast::ast::*;
use oxc::ast_visit::VisitJs;
use oxc::span::GetSpan;

use crate::mutants::collect::Collector;
use crate::mutants::site::{RemovalKind, SiteKind};

impl<'a> Collector<'a> {
    pub(super) fn visit_statement_list(
        &mut self,
        directives: &[Directive<'a>],
        statements: &[Statement<'a>],
    ) {
        let mut previous_is_open = directives
            .last()
            .is_some_and(|directive| !directive.span.source_text(self.source).ends_with(';'));
        for statement in statements {
            let before = self.sites.mutants.len();
            self.visit_statement(statement);
            if previous_is_open {
                self.close_previous_statement(before, statement.span().start);
            }
            previous_is_open = lacks_semicolon(statement, self.source);
        }
    }

    fn close_previous_statement(&mut self, first: usize, start: u32) {
        let at_start = self.sites.mutants[first..]
            .iter_mut()
            .filter(|mutant| mutant.span.start == start);
        for mutant in at_start {
            match mutant.site {
                SiteKind::Value | SiteKind::ChainRoot | SiteKind::ArrowBody => {
                    mutant.replacement = format!(";({})", mutant.replacement);
                }
                SiteKind::Removal(RemovalKind::Statement) => mutant.replacement.insert(0, ';'),
                SiteKind::Removal(_) => {}
            }
        }
    }
}

fn lacks_semicolon(statement: &Statement<'_>, source: &str) -> bool {
    let takes_semicolon = match statement {
        Statement::IfStatement(choice) => {
            let last = choice.alternate.as_ref().unwrap_or(&choice.consequent);
            return lacks_semicolon(last, source);
        }
        Statement::ForStatement(each) => return lacks_semicolon(&each.body, source),
        Statement::ForInStatement(each) => return lacks_semicolon(&each.body, source),
        Statement::ForOfStatement(each) => return lacks_semicolon(&each.body, source),
        Statement::WhileStatement(each) => return lacks_semicolon(&each.body, source),
        Statement::WithStatement(with) => return lacks_semicolon(&with.body, source),
        Statement::LabeledStatement(labeled) => return lacks_semicolon(&labeled.body, source),
        Statement::BlockStatement(_)
        | Statement::SwitchStatement(_)
        | Statement::TryStatement(_) => false,
        Statement::ExportDefaultDeclaration(export) => export.declaration.is_expression(),
        Statement::ExportDeclaration(export) => declaration_takes_semicolon(&export.declaration),
        other => other
            .as_declaration()
            .is_none_or(declaration_takes_semicolon),
    };
    takes_semicolon && !statement.span().source_text(source).ends_with(';')
}

fn declaration_takes_semicolon(declaration: &Declaration<'_>) -> bool {
    matches!(
        declaration,
        Declaration::VariableDeclaration(_)
            | Declaration::TSTypeAliasDeclaration(_)
            | Declaration::TSImportEqualsDeclaration(_)
    )
}
