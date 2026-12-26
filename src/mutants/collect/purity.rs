use oxc::ast::ast::*;
use oxc::semantic::Scoping;

use crate::mutants::site::{Comparison, Shadow};

pub fn compare_operator(replaced: BinaryOperator) -> Comparison {
    if replaced.is_equality() {
        Comparison::AlwaysDiffers
    } else {
        Comparison::Operands(Shadow::Operator(replaced))
    }
}

pub fn compare_constant(
    replaced: &Expression<'_>,
    constant: bool,
    in_test: bool,
    scoping: &Scoping,
) -> Comparison {
    if has_no_effect(replaced, scoping) && (in_test || is_boolean(replaced)) {
        return Comparison::Truth(constant);
    }
    if let Expression::BinaryExpression(binary) = replaced
        && (binary.operator.is_compare() || binary.operator.is_equality())
        && has_no_effect(&binary.left, scoping)
        && has_no_effect(&binary.right, scoping)
    {
        return Comparison::Operands(Shadow::Constant(constant));
    }
    Comparison::AlwaysDiffers
}

fn is_boolean(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::BooleanLiteral(_) => true,
        Expression::UnaryExpression(unary) => unary.operator == UnaryOperator::LogicalNot,
        Expression::BinaryExpression(binary) => binary.operator.is_equality(),
        Expression::LogicalExpression(logical) => {
            is_boolean(&logical.left) && is_boolean(&logical.right)
        }
        _ => false,
    }
}

fn is_nullish_literal(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::NullLiteral(_) => true,
        Expression::UnaryExpression(unary) => unary.operator == UnaryOperator::Void,
        _ => false,
    }
}

fn has_no_effect(expression: &Expression<'_>, scoping: &Scoping) -> bool {
    let free = |expression: &Expression<'_>| has_no_effect(expression, scoping);
    match expression {
        Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::BigIntLiteral(_)
        | Expression::StringLiteral(_) => true,
        Expression::Identifier(identifier) => is_local_variable(identifier, scoping),
        Expression::TSAsExpression(cast) => free(&cast.expression),
        Expression::TSNonNullExpression(non_null) => free(&non_null.expression),
        Expression::TSSatisfiesExpression(satisfies) => free(&satisfies.expression),
        Expression::TSTypeAssertion(assertion) => free(&assertion.expression),
        Expression::UnaryExpression(unary) => match unary.operator {
            UnaryOperator::LogicalNot | UnaryOperator::Typeof | UnaryOperator::Void => {
                free(&unary.argument)
            }
            UnaryOperator::UnaryNegation => {
                matches!(unary.argument, Expression::NumericLiteral(_))
            }
            _ => false,
        },
        Expression::BinaryExpression(binary) => {
            let coerces_nothing = match binary.operator {
                BinaryOperator::StrictEquality | BinaryOperator::StrictInequality => true,
                BinaryOperator::Equality | BinaryOperator::Inequality => {
                    is_nullish_literal(&binary.left) || is_nullish_literal(&binary.right)
                }
                _ => false,
            };
            coerces_nothing && free(&binary.left) && free(&binary.right)
        }
        Expression::LogicalExpression(logical) => free(&logical.left) && free(&logical.right),
        Expression::ConditionalExpression(choice) => {
            free(&choice.test) && free(&choice.consequent) && free(&choice.alternate)
        }
        _ => false,
    }
}

fn is_local_variable(identifier: &IdentifierReference<'_>, scoping: &Scoping) -> bool {
    let symbol = identifier
        .reference_id
        .get()
        .and_then(|reference| scoping.get_reference(reference).symbol_id());
    match symbol {
        Some(symbol) => {
            let flags = scoping.symbol_flags(symbol);
            !flags.is_import() && !flags.is_ambient()
        }
        None => identifier.name == "undefined",
    }
}
