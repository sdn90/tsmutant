use oxc::allocator::ArenaVec;
use oxc::ast::ast::{
    Argument, BinaryOperator, BindingIdentifier, Expression, IdentifierName, IdentifierReference,
    LogicalOperator, Program, SimpleAssignmentTarget, Statement, UpdateOperator,
};
use oxc::ast::builder::AstBuilder;
use oxc::ast_visit::VisitJs;
use oxc::span::SPAN;

use crate::mutants::id::MutantId;
use crate::mutants::site::Shadow;

pub const SWITCH: &str = "__tsmutant";
pub const ACTIVE: &str = "active";
pub const RECORD: &str = "record";
pub const REACH: &str = "reach";
pub const BINARY: &str = "binary";
pub const TRUTH: &str = "truth";
pub const EVAL_BINARY: &str = "evalBinary";
pub const EVAL_TRUTH: &str = "evalTruth";
pub const STEPS: &str = "steps";
pub const BUDGET: &str = "budget";
pub const OVER_BUDGET: &str = "overBudget";
pub const LITERAL: &str = "literal";
pub const SPREAD: &str = "spread";

pub fn is_name_taken(program: &Program<'_>) -> bool {
    let mut uses = SwitchNameUses { found: false };
    uses.visit_program(program);
    uses.found
}

struct SwitchNameUses {
    found: bool,
}

impl<'a> VisitJs<'a> for SwitchNameUses {
    fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
        self.found |= identifier.name == SWITCH;
    }

    fn visit_binding_identifier(&mut self, identifier: &BindingIdentifier<'a>) {
        self.found |= identifier.name == SWITCH;
    }
}

fn field<'a>(name: &'static str, builder: &AstBuilder<'a>) -> Expression<'a> {
    let switch = Expression::new_identifier(SPAN, SWITCH, builder);
    let property = IdentifierName::new(SPAN, name, builder);
    Expression::new_static_member_expression(SPAN, switch, property, false, builder)
}

pub fn is_field(expression: &Expression<'_>, name: &str) -> bool {
    let Expression::StaticMemberExpression(field) = expression else {
        return false;
    };
    let Expression::Identifier(object) = &field.object else {
        return false;
    };
    object.name == SWITCH && field.property.name == name
}

fn number<'a>(id: MutantId, builder: &AstBuilder<'a>) -> Expression<'a> {
    Expression::new_numeric_literal(SPAN, f64::from(id.0.get()), None, builder)
}

pub fn number_expr<'a>(id: MutantId, builder: &AstBuilder<'a>) -> Expression<'a> {
    number(id, builder)
}

pub fn literal<'a>(
    object: Expression<'a>,
    fields: Expression<'a>,
    whole_ids: Expression<'a>,
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    helper_call(LITERAL, [object, fields, whole_ids], builder)
}

pub fn spread<'a>(
    arguments: ArenaVec<'a, Argument<'a>>,
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    Expression::new_call_expression(SPAN, field(SPREAD, builder), None, arguments, false, builder)
}

fn helper_call<'a>(
    name: &'static str,
    arguments: impl IntoIterator<Item = Expression<'a>>,
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    let arguments = ArenaVec::from_iter_in(arguments.into_iter().map(Argument::from), builder);
    Expression::new_call_expression(SPAN, field(name, builder), None, arguments, false, builder)
}

pub fn is_active<'a>(id: MutantId, builder: &AstBuilder<'a>) -> Expression<'a> {
    let (active, id) = (field(ACTIVE, builder), number(id, builder));
    Expression::new_binary_expression(SPAN, active, BinaryOperator::StrictEquality, id, builder)
}

pub fn is_record<'a>(builder: &AstBuilder<'a>) -> Expression<'a> {
    field(RECORD, builder)
}

pub fn is_inactive<'a>(id: MutantId, builder: &AstBuilder<'a>) -> Expression<'a> {
    let (active, id) = (field(ACTIVE, builder), number(id, builder));
    Expression::new_binary_expression(SPAN, active, BinaryOperator::StrictInequality, id, builder)
}

pub fn reach<'a>(
    ids: impl IntoIterator<Item = MutantId>,
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    helper_call(
        REACH,
        ids.into_iter().map(|id| number(id, builder)),
        builder,
    )
}

pub fn record_reach<'a>(
    ids: impl IntoIterator<Item = MutantId>,
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    Expression::new_logical_expression(
        SPAN,
        is_record(builder),
        LogicalOperator::And,
        reach(ids, builder),
        builder,
    )
}

pub fn reach_statement<'a>(id: MutantId, builder: &AstBuilder<'a>) -> Statement<'a> {
    Statement::new_expression_statement(SPAN, reach([id], builder), builder)
}

pub fn record_reach_statement<'a>(id: MutantId, builder: &AstBuilder<'a>) -> Statement<'a> {
    Statement::new_if_statement(
        SPAN,
        is_record(builder),
        reach_statement(id, builder),
        None,
        builder,
    )
}

fn binary_with<'a>(
    helper: &'static str,
    operator: BinaryOperator,
    left: Expression<'a>,
    right: Expression<'a>,
    shadows: &[(MutantId, Shadow)],
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    let name = |operator: BinaryOperator| {
        Expression::new_string_literal(SPAN, operator.as_str(), None, builder)
    };
    let shadows = shadows.iter().flat_map(|&(id, shadow)| {
        let shadow = match shadow {
            Shadow::Operator(operator) => name(operator),
            Shadow::Constant(value) => Expression::new_boolean_literal(SPAN, value, builder),
        };
        [number(id, builder), shadow]
    });
    helper_call(
        helper,
        [name(operator), left, right].into_iter().chain(shadows),
        builder,
    )
}

pub fn binary<'a>(
    operator: BinaryOperator,
    left: Expression<'a>,
    right: Expression<'a>,
    shadows: &[(MutantId, Shadow)],
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    binary_with(BINARY, operator, left, right, shadows, builder)
}

pub fn eval_binary<'a>(
    operator: BinaryOperator,
    left: Expression<'a>,
    right: Expression<'a>,
    shadows: &[(MutantId, Shadow)],
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    binary_with(EVAL_BINARY, operator, left, right, shadows, builder)
}

fn truth_with<'a>(
    helper: &'static str,
    value: Expression<'a>,
    constants: &[(MutantId, bool)],
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    let constants = constants.iter().flat_map(|&(id, constant)| {
        [
            number(id, builder),
            Expression::new_boolean_literal(SPAN, constant, builder),
        ]
    });
    helper_call(helper, std::iter::once(value).chain(constants), builder)
}

pub fn truth<'a>(
    value: Expression<'a>,
    constants: &[(MutantId, bool)],
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    truth_with(TRUTH, value, constants, builder)
}

pub fn eval_truth<'a>(
    value: Expression<'a>,
    constants: &[(MutantId, bool)],
    builder: &AstBuilder<'a>,
) -> Expression<'a> {
    truth_with(EVAL_TRUTH, value, constants, builder)
}

fn next_step<'a>(builder: &AstBuilder<'a>) -> Expression<'a> {
    let switch = Expression::new_identifier(SPAN, SWITCH, builder);
    let property = IdentifierName::new(SPAN, STEPS, builder);
    let steps = SimpleAssignmentTarget::new_static_member_expression(
        SPAN, switch, property, false, builder,
    );
    Expression::new_update_expression(SPAN, UpdateOperator::Increment, true, steps, builder)
}

pub fn count_step<'a>(
    within_budget: Option<Statement<'a>>,
    builder: &AstBuilder<'a>,
) -> Statement<'a> {
    let (steps, budget) = (next_step(builder), field(BUDGET, builder));
    let passed = BinaryOperator::GreaterThan;
    let test = Expression::new_binary_expression(SPAN, steps, passed, budget, builder);
    let stop = helper_call(OVER_BUDGET, [], builder);
    let stop = Statement::new_expression_statement(SPAN, stop, builder);
    Statement::new_if_statement(SPAN, test, stop, within_budget, builder)
}

pub fn count_step_expression<'a>(builder: &AstBuilder<'a>) -> Expression<'a> {
    let (steps, budget) = (next_step(builder), field(BUDGET, builder));
    let test = Expression::new_binary_expression(
        SPAN,
        steps,
        BinaryOperator::GreaterThan,
        budget,
        builder,
    );
    let stop = helper_call(OVER_BUDGET, [], builder);
    Expression::new_logical_expression(SPAN, test, LogicalOperator::And, stop, builder)
}

pub fn is_step(statement: &Statement<'_>) -> bool {
    let Statement::IfStatement(step) = statement else {
        return false;
    };
    matches!(&step.test, Expression::BinaryExpression(test) if is_field(&test.right, BUDGET))
}

pub fn is_step_expression(expression: &Expression<'_>) -> bool {
    let Expression::LogicalExpression(step) = expression else {
        return false;
    };
    step.operator == LogicalOperator::And
        && matches!(&step.left, Expression::BinaryExpression(test) if is_field(&test.right, BUDGET))
}
