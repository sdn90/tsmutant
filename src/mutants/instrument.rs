use oxc::allocator::{Allocator, ArenaVec, CloneIn, TakeIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::{VisitJs, VisitJsMut, walk_js, walk_js_mut};
use oxc::span::{GetSpan, SPAN, Span};

use crate::mutants::id::MutantId;
use crate::mutants::site::{Comparison, ExpressionMutant, RemovalKind, SiteTable};
use crate::mutants::{carriers, spine, steps, switch};

pub fn mutant_build<'a>(
    allocator: &'a Allocator,
    program: &Program<'a>,
    sites: &SiteTable<'a>,
) -> Program<'a> {
    instrument(allocator, program, sites, Build::Mutant)
}

pub fn baseline_build<'a>(
    allocator: &'a Allocator,
    program: &Program<'a>,
    sites: &SiteTable<'a>,
) -> Program<'a> {
    instrument(allocator, program, sites, Build::Baseline)
}

pub fn unified_build<'a>(
    allocator: &'a Allocator,
    program: &Program<'a>,
    sites: &SiteTable<'a>,
) -> Program<'a> {
    instrument(allocator, program, sites, Build::Unified)
}

#[derive(Clone, Copy)]
enum Build {
    Mutant,
    Baseline,
    Unified,
}

struct Instrumenter<'a, 's> {
    allocator: &'a Allocator,
    builder: AstBuilder<'a>,
    sites: &'s SiteTable<'a>,
    build: Build,
    sorted_spans: Vec<Span>,
}

fn sorted_site_spans(sites: &SiteTable<'_>) -> Vec<Span> {
    let mut spans: Vec<Span> = sites
        .expressions
        .keys()
        .copied()
        .chain(sites.removals.keys().map(|(_, span)| *span))
        .collect();
    spans.sort_unstable_by_key(|span| (span.start, span.end));
    spans.dedup();
    spans
}

struct SpreadFinder {
    found: bool,
}

impl<'a> VisitJs<'a> for SpreadFinder {
    fn visit_object_property_kind(&mut self, kind: &ObjectPropertyKind<'a>) {
        if matches!(kind, ObjectPropertyKind::SpreadProperty(_)) {
            self.found = true;
            return;
        }
        walk_js::walk_object_property_kind(self, kind);
    }
}

fn has_nested_spread(expression: &Expression<'_>) -> bool {
    let mut finder = SpreadFinder { found: false };
    finder.visit_expression(expression);
    finder.found
}

fn instrument<'a>(
    allocator: &'a Allocator,
    original: &Program<'a>,
    sites: &SiteTable<'a>,
    build: Build,
) -> Program<'a> {
    let mut program = original.clone_in_with_semantic_ids(allocator);
    let builder = AstBuilder::from_program(allocator, &program);
    let sorted_spans = if matches!(build, Build::Unified) {
        sorted_site_spans(sites)
    } else {
        vec![]
    };
    Instrumenter {
        allocator,
        builder,
        sites,
        build,
        sorted_spans,
    }
    .visit_program(&mut program);
    if !switch::is_name_taken(original) {
        steps::count_loop_steps(allocator, &mut program);
    }
    program
}

fn replace_on_spine<'a>(site: &mut Expression<'a>, node: Span, replacement: Expression<'a>) {
    if site.span() == node {
        *site = replacement;
        return;
    }
    let next = match site {
        Expression::ChainExpression(chain) => spine::chain_target_mut(&mut chain.expression),
        Expression::UnaryExpression(reference) => &mut reference.argument,
        Expression::NewExpression(new) => &mut new.callee,
        Expression::TaggedTemplateExpression(tagged) => &mut tagged.tag,
        Expression::TSAsExpression(cast) => &mut cast.expression,
        Expression::TSSatisfiesExpression(satisfies) => &mut satisfies.expression,
        Expression::TSTypeAssertion(assertion) => &mut assertion.expression,
        Expression::TSInstantiationExpression(instantiation) => &mut instantiation.expression,
        link => spine::link_target_mut(link).expect("a mutated node is on the spine of its site"),
    };
    replace_on_spine(next, node, replacement);
}

impl<'a> Instrumenter<'a, '_> {
    fn removal(&self, kind: RemovalKind, span: Span) -> Option<MutantId> {
        self.sites.removals.get(&(kind, span)).copied()
    }

    fn arm(&self, site: &Expression<'a>, mutant: &ExpressionMutant<'a>) -> Expression<'a> {
        let replacement = mutant.replacement.clone_in(self.allocator);
        if mutant.node == site.span() {
            return replacement;
        }
        let mut arm = site.clone_in(self.allocator);
        replace_on_spine(&mut arm, mutant.node, replacement);
        arm
    }

    fn has_nested_site(&self, outer: Span) -> bool {
        let start = self
            .sorted_spans
            .partition_point(|span| span.start < outer.start);
        self.sorted_spans[start..]
            .iter()
            .take_while(|span| span.start <= outer.end)
            .any(|&span| span != outer && span.end <= outer.end)
    }

    fn wrap_arms(
        &self,
        mut fallback: Expression<'a>,
        arms: Vec<(MutantId, Expression<'a>)>,
    ) -> Expression<'a> {
        for (id, arm) in arms.into_iter().rev() {
            let test = switch::is_active(id, &self.builder);
            let span = fallback.span();
            fallback =
                Expression::new_conditional_expression(span, test, arm, fallback, &self.builder);
        }
        fallback
    }

    fn switch_expression(&mut self, site: &mut Expression<'a>, mutants: &[ExpressionMutant<'a>]) {
        let arms: Vec<_> = mutants
            .iter()
            .map(|mutant| (mutant.id, self.arm(site, mutant)))
            .collect();
        walk_js_mut::walk_expression(self, site);
        let fallback = site.take_in(&self.allocator);
        *site = self.wrap_arms(fallback, arms);
    }

    fn unified_expression(&mut self, site: &mut Expression<'a>, mutants: &[ExpressionMutant<'a>]) {
        let arms: Vec<_> = mutants
            .iter()
            .map(|mutant| (mutant.id, self.arm(site, mutant)))
            .collect();
        let span = site.span();
        let mut shadows = vec![];
        let mut constants = vec![];
        for mutant in mutants {
            match mutant.comparison {
                Comparison::AlwaysDiffers => {}
                Comparison::Operands(shadow) => shadows.push((mutant.id, shadow)),
                Comparison::Truth(constant) => constants.push((mutant.id, constant)),
            }
        }
        let has_comparison = !shadows.is_empty() || !constants.is_empty();
        let is_leaf = !self.has_nested_site(span) && !has_nested_spread(site);
        let original_leaf = (has_comparison && is_leaf).then(|| site.clone_in(self.allocator));
        walk_js_mut::walk_expression(self, site);
        let fallback = if !has_comparison {
            let value = site.take_in(&self.allocator);
            let reach = switch::record_reach(mutants.iter().map(|mutant| mutant.id), &self.builder);
            Expression::new_sequence_expression(span, [reach, value], &self.builder)
        } else if let Some(original_leaf) = original_leaf {
            let mut value = site.take_in(&self.allocator);
            if !shadows.is_empty() {
                let Expression::BinaryExpression(binary) = value else {
                    unreachable!("only a binary expression has operands to compare")
                };
                let binary = binary.unbox();
                value = switch::binary(
                    binary.operator,
                    binary.left,
                    binary.right,
                    &shadows,
                    &self.builder,
                );
            }
            if !constants.is_empty() {
                value = switch::truth(value, &constants, &self.builder);
            }
            let reach = switch::reach(mutants.iter().map(|mutant| mutant.id), &self.builder);
            let recorded = Expression::new_sequence_expression(span, [reach, value], &self.builder);
            Expression::new_conditional_expression(
                span,
                switch::is_record(&self.builder),
                recorded,
                original_leaf,
                &self.builder,
            )
        } else {
            let mut value = site.take_in(&self.allocator);
            if !shadows.is_empty() {
                let Expression::BinaryExpression(binary) = value else {
                    unreachable!("only a binary expression has operands to compare")
                };
                let binary = binary.unbox();
                value = switch::eval_binary(
                    binary.operator,
                    binary.left,
                    binary.right,
                    &shadows,
                    &self.builder,
                );
            }
            if !constants.is_empty() {
                value = switch::eval_truth(value, &constants, &self.builder);
            }
            let reach = switch::record_reach(mutants.iter().map(|mutant| mutant.id), &self.builder);
            Expression::new_sequence_expression(span, [reach, value], &self.builder)
        };
        *site = self.wrap_arms(fallback, arms);
    }

    fn record_expression(&mut self, site: &mut Expression<'a>, mutants: &[ExpressionMutant<'a>]) {
        walk_js_mut::walk_expression(self, site);
        let span = site.span();
        let mut shadows = vec![];
        let mut constants = vec![];
        for mutant in mutants {
            match mutant.comparison {
                Comparison::AlwaysDiffers => {}
                Comparison::Operands(shadow) => shadows.push((mutant.id, shadow)),
                Comparison::Truth(constant) => constants.push((mutant.id, constant)),
            }
        }
        let mut value = site.take_in(&self.allocator);
        if !shadows.is_empty() {
            let Expression::BinaryExpression(binary) = value else {
                unreachable!("only a binary expression has operands to compare")
            };
            let binary = binary.unbox();
            value = switch::binary(
                binary.operator,
                binary.left,
                binary.right,
                &shadows,
                &self.builder,
            );
        }
        if !constants.is_empty() {
            value = switch::truth(value, &constants, &self.builder);
        }
        let reach = switch::reach(mutants.iter().map(|mutant| mutant.id), &self.builder);
        *site = Expression::new_sequence_expression(span, [reach, value], &self.builder);
    }

    fn guard(&self, id: MutantId, original: Statement<'a>) -> Statement<'a> {
        let test = switch::is_inactive(id, &self.builder);
        Statement::new_if_statement(SPAN, test, original, None, &self.builder)
    }

    fn guard_all(&self, id: MutantId, statements: &mut ArenaVec<'a, Statement<'a>>) {
        match self.build {
            Build::Mutant => {
                let original = statements.take_in(&self.allocator);
                let block = Statement::new_block_statement(SPAN, original, &self.builder);
                statements.push(self.guard(id, block));
            }
            Build::Baseline => statements.insert(0, switch::reach_statement(id, &self.builder)),
            Build::Unified => {
                let original = statements.take_in(&self.allocator);
                let block = Statement::new_block_statement(SPAN, original, &self.builder);
                statements.push(switch::record_reach_statement(id, &self.builder));
                statements.push(self.guard(id, block));
            }
        }
    }

    fn guard_function(&self, id: MutantId, statements: &mut ArenaVec<'a, Statement<'a>>) {
        let first = match self.build {
            Build::Mutant => {
                let leave = Statement::new_return_statement(SPAN, None, &self.builder);
                let test = switch::is_active(id, &self.builder);
                Statement::new_if_statement(SPAN, test, leave, None, &self.builder)
            }
            Build::Baseline => switch::reach_statement(id, &self.builder),
            Build::Unified => {
                let leave = Statement::new_return_statement(SPAN, None, &self.builder);
                let skip = Statement::new_if_statement(
                    SPAN,
                    switch::is_active(id, &self.builder),
                    leave,
                    None,
                    &self.builder,
                );
                Statement::new_if_statement(
                    SPAN,
                    switch::is_record(&self.builder),
                    switch::reach_statement(id, &self.builder),
                    Some(skip),
                    &self.builder,
                )
            }
        };
        statements.insert(0, first);
    }

    fn guard_statement(&self, id: MutantId, statement: &mut Statement<'a>) {
        let original = statement.take_in(&self.allocator);
        let body = match self.build {
            Build::Mutant => ArenaVec::from_array_in([self.guard(id, original)], &self.builder),
            Build::Baseline => {
                let reach = switch::reach_statement(id, &self.builder);
                ArenaVec::from_array_in([reach, original], &self.builder)
            }
            Build::Unified => {
                let reach = switch::record_reach_statement(id, &self.builder);
                ArenaVec::from_array_in([reach, self.guard(id, original)], &self.builder)
            }
        };
        *statement = Statement::new_block_statement(SPAN, body, &self.builder);
    }

    fn absent_loop_test(&self, id: MutantId) -> Expression<'a> {
        match self.build {
            Build::Mutant => switch::is_inactive(id, &self.builder),
            Build::Baseline => {
                let forever = Expression::new_boolean_literal(SPAN, true, &self.builder);
                let reach = switch::reach([id], &self.builder);
                Expression::new_sequence_expression(SPAN, [reach, forever], &self.builder)
            }
            Build::Unified => {
                let forever = Expression::new_boolean_literal(SPAN, true, &self.builder);
                let reach = switch::reach([id], &self.builder);
                let recorded =
                    Expression::new_sequence_expression(SPAN, [reach, forever], &self.builder);
                Expression::new_conditional_expression(
                    SPAN,
                    switch::is_record(&self.builder),
                    recorded,
                    switch::is_inactive(id, &self.builder),
                    &self.builder,
                )
            }
        }
    }
}

impl<'a> VisitJsMut<'a> for Instrumenter<'a, '_> {
    fn visit_expression(&mut self, expression: &mut Expression<'a>) {
        let sites = self.sites;
        let expr_span = expression.span();
        if matches!(self.build, Build::Baseline | Build::Unified)
            && let Expression::ObjectExpression(object) = expression
        {
            let is_unified = matches!(self.build, Build::Unified);
            if carriers::has_spread(object) {
                let arms = if is_unified {
                    sites
                        .expressions
                        .get(&expr_span)
                        .into_iter()
                        .flatten()
                        .map(|mutant| (mutant.id, self.arm(expression, mutant)))
                        .collect()
                } else {
                    vec![]
                };
                let Expression::ObjectExpression(object) = expression else {
                    unreachable!()
                };
                walk_js_mut::walk_object_expression(self, object);
                let mut value = carriers::rewrite_spread(&self.builder, object);
                if let Some(mutants) = sites.expressions.get(&expr_span) {
                    let ids = mutants.iter().map(|mutant| mutant.id);
                    let reach = if is_unified {
                        switch::record_reach(ids, &self.builder)
                    } else {
                        switch::reach(ids, &self.builder)
                    };
                    value = Expression::new_sequence_expression(
                        expr_span,
                        [reach, value],
                        &self.builder,
                    );
                }
                *expression = if is_unified {
                    self.wrap_arms(value, arms)
                } else {
                    value
                };
                return;
            }
            if carriers::can_carry_object(object, sites) {
                let field_mutants =
                    carriers::collect_inert_field_mutants(self.allocator, object, sites);
                let whole_mutants = sites.expressions.get(&expr_span).map(Vec::as_slice);
                let whole_ids = carriers::whole_object_mutant_ids(whole_mutants);
                let non_whole: Vec<_> = whole_mutants
                    .into_iter()
                    .flatten()
                    .filter(|mutant| !whole_ids.contains(&mutant.id))
                    .collect();
                let arms = if is_unified {
                    non_whole
                        .iter()
                        .map(|mutant| (mutant.id, self.arm(expression, mutant)))
                        .collect()
                } else {
                    vec![]
                };
                let non_whole_ids: Vec<_> = non_whole.iter().map(|mutant| mutant.id).collect();
                let Expression::ObjectExpression(object) = expression else {
                    unreachable!()
                };
                for property in &mut object.properties {
                    if let ObjectPropertyKind::ObjectProperty(prop) = property {
                        let is_carried = carriers::is_inert_literal(&prop.value)
                            && sites
                                .expressions
                                .get(&prop.value.span())
                                .is_some_and(|mutants| {
                                    mutants
                                        .iter()
                                        .all(|mutant| carriers::is_inert_literal(&mutant.replacement))
                                });
                        if !is_carried {
                            walk_js_mut::walk_object_property(self, prop);
                        }
                    }
                }
                let owned = expression.take_in(&self.allocator);
                let mut wrapped = carriers::wrap_observed_object(
                    &self.builder,
                    owned,
                    field_mutants,
                    &whole_ids,
                );
                if !non_whole_ids.is_empty() {
                    let reach = if is_unified {
                        switch::record_reach(non_whole_ids, &self.builder)
                    } else {
                        switch::reach(non_whole_ids, &self.builder)
                    };
                    wrapped = Expression::new_sequence_expression(
                        expr_span,
                        [reach, wrapped],
                        &self.builder,
                    );
                }
                *expression = if is_unified {
                    self.wrap_arms(wrapped, arms)
                } else {
                    wrapped
                };
                return;
            }
        }
        match (sites.expressions.get(&expression.span()), self.build) {
            (None, _) => walk_js_mut::walk_expression(self, expression),
            (Some(mutants), Build::Mutant) => self.switch_expression(expression, mutants),
            (Some(mutants), Build::Baseline) => self.record_expression(expression, mutants),
            (Some(mutants), Build::Unified) => self.unified_expression(expression, mutants),
        }
    }

    fn visit_function_body(&mut self, body: &mut FunctionBody<'a>) {
        walk_js_mut::walk_function_body(self, body);
        if let Some(id) = self.removal(RemovalKind::FunctionBody, body.span) {
            self.guard_function(id, &mut body.statements);
        }
    }

    fn visit_block_statement(&mut self, block: &mut BlockStatement<'a>) {
        walk_js_mut::walk_block_statement(self, block);
        if let Some(id) = self.removal(RemovalKind::Block, block.span) {
            self.guard_all(id, &mut block.body);
        }
    }

    fn visit_statement(&mut self, statement: &mut Statement<'a>) {
        walk_js_mut::walk_statement(self, statement);
        if let Some(id) = self.removal(RemovalKind::Statement, statement.span()) {
            self.guard_statement(id, statement);
        }
    }

    fn visit_switch_case(&mut self, case: &mut SwitchCase<'a>) {
        walk_js_mut::walk_switch_case(self, case);
        if let Some(id) = self.removal(RemovalKind::CaseBody, case.span) {
            self.guard_all(id, &mut case.consequent);
        }
    }

    fn visit_for_statement(&mut self, statement: &mut ForStatement<'a>) {
        walk_js_mut::walk_for_statement(self, statement);
        if let Some(id) = self.removal(RemovalKind::AbsentLoopTest, statement.span) {
            statement.test = Some(self.absent_loop_test(id));
        }
    }
}
