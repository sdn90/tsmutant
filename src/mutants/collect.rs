use std::cell::Cell;
use std::collections::HashSet;
use std::num::NonZeroU32;

use oxc::allocator::{Allocator, ArenaBox, ArenaVec, CloneIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{VisitJs, walk_js};
use oxc::semantic::{Scoping, SemanticBuilder};
use oxc::span::{GetSpan, Span};
use oxc::syntax::scope::{ScopeFlags, ScopeId};

use crate::mutants::collect::dynamic_names::scopes_with_dynamic_names;
use crate::mutants::collect::hoisting::{declares_hoisted_name, shares_declaration};
use crate::mutants::collect::purity::{compare_constant, compare_operator};
use crate::mutants::collect::replacements::{Replacer, Role, is_bare_name};
use crate::mutants::id::MutantId;
use crate::mutants::site::{
    Comparison, ExpressionMutant, Mutant, Mutator, RemovalKind, SiteKind, SiteTable,
};
use crate::mutants::source;
use crate::mutants::switch;

mod dynamic_names;
mod expressions;
mod hoisting;
mod operators;
mod purity;
mod regex;
mod replacements;
mod semicolons;

pub fn collect_sites<'a>(
    allocator: &'a Allocator,
    program: &Program<'a>,
    first: MutantId,
) -> SiteTable<'a> {
    if switch::is_name_taken(program) {
        return SiteTable::default();
    }
    let scoping = SemanticBuilder::new()
        .build(program)
        .semantic
        .into_scoping();
    let builder = AstBuilder::from_program(allocator, program);
    let mut collector = Collector {
        replacer: Replacer { allocator, builder },
        source: program.source_text,
        dynamic_names: scopes_with_dynamic_names(&scoping),
        scoping,
        next: first,
        in_derived_class: false,
        in_dynamic_names: false,
        sites: SiteTable::default(),
    };
    collector.in_dynamic_names = collector.has_dynamic_names(&program.scope_id);
    collector.visit_program(program);
    collector.sites
}

struct Collector<'a> {
    replacer: Replacer<'a>,
    source: &'a str,
    scoping: Scoping,
    dynamic_names: HashSet<ScopeId>,
    next: MutantId,
    in_derived_class: bool,
    in_dynamic_names: bool,
    sites: SiteTable<'a>,
}

impl<'a> Collector<'a> {
    fn record(&mut self, mutator: Mutator, site: SiteKind, span: Span, text: String) -> MutantId {
        let id = self.next;
        let next = id.0.get().checked_add(1).and_then(NonZeroU32::new);
        self.next = MutantId(next.expect("fewer than 2^32 mutants"));
        self.sites.mutants.push(Mutant {
            id,
            mutator,
            site,
            span,
            replacement: text,
        });
        id
    }

    fn has_dynamic_names(&self, scope: &Cell<Option<ScopeId>>) -> bool {
        let scope = scope.get().expect("the semantic pass sets each scope");
        self.dynamic_names.contains(&scope)
    }

    fn visit_in_function(&mut self, scope: &Cell<Option<ScopeId>>, walk: impl FnOnce(&mut Self)) {
        if self.has_dynamic_names(scope) {
            return;
        }
        let outer = std::mem::replace(&mut self.in_dynamic_names, false);
        walk(self);
        self.in_dynamic_names = outer;
    }

    fn remove(&mut self, mutator: Mutator, kind: RemovalKind, span: Span, text: String) {
        if self.in_dynamic_names {
            return;
        }
        let id = self.record(mutator, SiteKind::Removal(kind), span, text);
        self.sites.removals.insert((kind, span), id);
    }

    fn mutate(&mut self, original: &Expression<'a>, role: Role<'_>, root: Span) {
        if self.in_dynamic_names {
            return;
        }
        let node = original.span();
        for (mutator, replacement) in self.replacer.replacements(original, role) {
            let root = match role {
                Role::TypeofOperand { whole } if is_bare_name(&replacement) => whole,
                _ => root,
            };
            let site = match mutator {
                _ if root != node => SiteKind::ChainRoot,
                Mutator::ArrowFunction => SiteKind::ArrowBody,
                _ => SiteKind::Value,
            };
            let comparison = if site == SiteKind::Value {
                self.compare(original, &replacement, mutator, role)
            } else {
                Comparison::AlwaysDiffers
            };
            let id = self.record(mutator, site, node, source::print_expression(&replacement));
            let mutant = ExpressionMutant {
                id,
                node,
                replacement,
                comparison,
            };
            self.sites.expressions.entry(root).or_default().push(mutant);
        }
    }

    fn compare(
        &self,
        original: &Expression<'a>,
        replacement: &Expression<'a>,
        mutator: Mutator,
        role: Role<'_>,
    ) -> Comparison {
        match (mutator, replacement) {
            (Mutator::ConditionalExpression, Expression::BooleanLiteral(constant)) => {
                let in_test = matches!(role, Role::IfTest | Role::LoopTest);
                compare_constant(original, constant.value, in_test, &self.scoping)
            }
            (_, Expression::BinaryExpression(swapped))
                if matches!(original, Expression::BinaryExpression(_)) =>
            {
                compare_operator(swapped.operator)
            }
            _ => Comparison::AlwaysDiffers,
        }
    }

    fn visit_removable_statement(&mut self, span: Span, walk: impl FnOnce(&mut Self)) {
        let before = self.sites.mutants.len();
        walk(self);
        if self.sites.mutants.len() == before {
            self.remove(
                Mutator::CallExpression,
                RemovalKind::Statement,
                span,
                ";".into(),
            );
        }
    }
}

impl<'a> VisitJs<'a> for Collector<'a> {
    fn visit_program(&mut self, program: &Program<'a>) {
        self.visit_statement_list(&program.directives, &program.body);
    }

    fn visit_statements(&mut self, statements: &ArenaVec<'a, Statement<'a>>) {
        self.visit_statement_list(&[], statements);
    }

    fn visit_expression(&mut self, expression: &Expression<'a>) {
        self.visit_in_role(expression, Role::Value, None);
    }

    fn visit_simple_assignment_target(&mut self, target: &SimpleAssignmentTarget<'a>) {
        match target.get_expression() {
            Some(wrapped) => self.visit_assigned_expression(wrapped),
            None => walk_js::walk_simple_assignment_target(self, target),
        }
    }

    fn visit_arrow_function_expression(&mut self, arrow: &ArrowFunctionExpression<'a>) {
        self.visit_in_function(&arrow.scope_id, |collector| {
            collector.visit_formal_parameters(&arrow.params);
            match &arrow.body {
                ArrowFunctionBody::FunctionBody(body) => collector.visit_function_body(body),
                body => collector.visit_in_role(body.to_expression(), Role::ArrowBody, None),
            }
        });
    }

    fn visit_function(&mut self, function: &Function<'a>, flags: ScopeFlags) {
        self.visit_in_function(&function.scope_id, |collector| {
            walk_js::walk_function(collector, function, flags);
        });
    }

    fn visit_with_statement(&mut self, _statement: &WithStatement<'a>) {}

    fn visit_function_body(&mut self, body: &FunctionBody<'a>) {
        if !body.statements.is_empty() {
            let directives: Vec<_> = body
                .directives
                .iter()
                .map(|directive| directive.span.source_text(self.source))
                .collect();
            let text = format!("{{{}}}", directives.join("\n"));
            self.remove(
                Mutator::BlockStatement,
                RemovalKind::FunctionBody,
                body.span,
                text,
            );
        }
        self.visit_statement_list(&body.directives, &body.statements);
    }

    fn visit_block_statement(&mut self, block: &BlockStatement<'a>) {
        if !block.body.is_empty() && !declares_hoisted_name(&block.body) {
            self.remove(
                Mutator::BlockStatement,
                RemovalKind::Block,
                block.span,
                "{}".into(),
            );
        }
        self.visit_statements(&block.body);
    }

    fn visit_expression_statement(&mut self, statement: &ExpressionStatement<'a>) {
        match &statement.expression {
            Expression::CallExpression(call) if !matches!(call.callee, Expression::Super(_)) => {
                self.visit_removable_statement(statement.span, |collector| {
                    collector.visit_expression(&statement.expression);
                });
            }
            Expression::StringLiteral(_) => {}
            expression => self.visit_expression(expression),
        }
    }

    fn visit_throw_statement(&mut self, statement: &ThrowStatement<'a>) {
        if matches!(statement.argument, Expression::NewExpression(_)) {
            self.visit_removable_statement(statement.span, |collector| {
                collector.visit_expression(&statement.argument);
            });
        } else {
            self.visit_expression(&statement.argument);
        }
    }

    fn visit_if_statement(&mut self, statement: &IfStatement<'a>) {
        self.visit_in_role(&statement.test, Role::IfTest, None);
        self.visit_statement(&statement.consequent);
        if let Some(alternate) = &statement.alternate {
            self.visit_statement(alternate);
        }
    }

    fn visit_while_statement(&mut self, statement: &WhileStatement<'a>) {
        self.visit_in_role(&statement.test, Role::LoopTest, None);
        self.visit_statement(&statement.body);
    }

    fn visit_do_while_statement(&mut self, statement: &DoWhileStatement<'a>) {
        self.visit_statement(&statement.body);
        self.visit_in_role(&statement.test, Role::LoopTest, None);
    }

    fn visit_for_statement(&mut self, statement: &ForStatement<'a>) {
        if let Some(init) = &statement.init {
            self.visit_for_statement_init(init);
        }
        match &statement.test {
            Some(test) => self.visit_in_role(test, Role::LoopTest, None),
            None => {
                let mut never = statement.clone_in(self.replacer.allocator);
                let test = Expression::new_boolean_literal(statement.span, false, &self.replacer);
                never.test = Some(test);
                let never = Statement::ForStatement(ArenaBox::new_in(never, &self.replacer));
                let text = source::print_statement(&never);
                let kind = RemovalKind::AbsentLoopTest;
                self.remove(Mutator::ConditionalExpression, kind, statement.span, text);
            }
        }
        if let Some(update) = &statement.update {
            self.visit_expression(update);
        }
        self.visit_statement(&statement.body);
    }

    fn visit_switch_cases(&mut self, cases: &ArenaVec<'a, SwitchCase<'a>>) {
        for (index, case) in cases.iter().enumerate() {
            if !case.consequent.is_empty()
                && !declares_hoisted_name(&case.consequent)
                && !shares_declaration(cases, index)
            {
                let text = match &case.test {
                    Some(test) => format!("case {}:", source::print_expression(test)),
                    None => "default:".into(),
                };
                let kind = RemovalKind::CaseBody;
                self.remove(Mutator::ConditionalExpression, kind, case.span, text);
            }
            self.visit_switch_case(case);
        }
    }

    fn visit_class(&mut self, class: &Class<'a>) {
        if class.declare {
            return;
        }
        if let Some(heritage) = &class.heritage {
            self.visit_class_heritage(heritage);
        }
        let outer = std::mem::replace(&mut self.in_derived_class, class.heritage.is_some());
        self.visit_class_body(&class.body);
        self.in_derived_class = outer;
    }

    fn visit_property_key(&mut self, key: &PropertyKey<'a>) {
        if !matches!(key, PropertyKey::StringLiteral(_)) {
            walk_js::walk_property_key(self, key);
        }
    }

    fn visit_property_definition(&mut self, property: &PropertyDefinition<'a>) {
        if !property.declare && !property.r#type.is_abstract() {
            walk_js::walk_property_definition(self, property);
        }
    }

    fn visit_accessor_property(&mut self, property: &AccessorProperty<'a>) {
        if !property.r#type.is_abstract() {
            walk_js::walk_accessor_property(self, property);
        }
    }

    fn visit_method_definition(&mut self, method: &MethodDefinition<'a>) {
        let Some(body) = &method.value.body else {
            return;
        };
        self.visit_property_key(&method.key);
        self.visit_in_function(&method.value.scope_id, |collector| {
            collector.visit_formal_parameters(&method.value.params);
            if method.kind.is_constructor() && collector.in_derived_class {
                collector.visit_statement_list(&body.directives, &body.statements);
            } else {
                collector.visit_function_body(body);
            }
        });
    }

    fn visit_variable_declaration(&mut self, declaration: &VariableDeclaration<'a>) {
        if !declaration.declare {
            walk_js::walk_variable_declaration(self, declaration);
        }
    }

    fn visit_ts_namespace_declaration(&mut self, namespace: &TSNamespaceDeclaration<'a>) {
        if !namespace.declare {
            walk_js::walk_ts_namespace_declaration(self, namespace);
        }
    }

    fn visit_decorator(&mut self, _decorator: &Decorator<'a>) {}

    fn visit_ts_enum_declaration(&mut self, _enumeration: &TSEnumDeclaration<'a>) {}

    fn visit_ts_external_module_declaration(&mut self, _module: &TSExternalModuleDeclaration<'a>) {}

    fn visit_ts_global_declaration(&mut self, _global: &TSGlobalDeclaration<'a>) {}
}
