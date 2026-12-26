use oxc::allocator::{Allocator, ArenaVec, CloneIn, TakeIn};
use oxc::ast::ast::*;
use oxc::ast::builder::AstBuilder;
use oxc::span::{GetSpan, SPAN};

use crate::mutants::id::MutantId;
use crate::mutants::site::{ExpressionMutant, SiteTable};
use crate::mutants::switch;

pub fn is_inert_literal(expression: &Expression<'_>) -> bool {
    match expression {
        Expression::StringLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_)
        | Expression::BigIntLiteral(_) => true,
        Expression::TemplateLiteral(template) => template.expressions.is_empty(),
        _ => false,
    }
}

fn static_property_key<'a>(property: &ObjectProperty<'a>) -> Option<&'a str> {
    let key = match &property.key {
        PropertyKey::StaticIdentifier(id) => id.name.as_str(),
        PropertyKey::StringLiteral(text) => text.value.as_str()?,
        _ => return None,
    };
    (key != "__proto__").then_some(key)
}

pub fn has_spread(object: &ObjectExpression<'_>) -> bool {
    object
        .properties
        .iter()
        .any(|property| matches!(property, ObjectPropertyKind::SpreadProperty(_)))
}

pub fn rewrite_spread<'a>(
    builder: &AstBuilder<'a>,
    object: &mut ObjectExpression<'a>,
) -> Expression<'a> {
    let properties = object.properties.take_in(builder);
    let mut args = ArenaVec::new_in(builder);
    let mut chunk = ArenaVec::new_in(builder);

    for property in properties {
        match property {
            ObjectPropertyKind::SpreadProperty(spread) => {
                if !chunk.is_empty() {
                    let obj = Expression::new_object_expression(SPAN, chunk, builder);
                    args.push(Argument::from(obj));
                    chunk = ArenaVec::new_in(builder);
                }
                args.push(Argument::from(spread.unbox().argument));
            }
            other => chunk.push(other),
        }
    }
    if !chunk.is_empty() {
        let obj = Expression::new_object_expression(SPAN, chunk, builder);
        args.push(Argument::from(obj));
    }
    switch::spread(args, builder)
}

pub fn can_carry_object(object: &ObjectExpression<'_>, sites: &SiteTable<'_>) -> bool {
    if has_spread(object) {
        return false;
    }
    object.properties.iter().any(|property| {
        let ObjectPropertyKind::ObjectProperty(prop) = property else {
            return false;
        };
        static_property_key(prop).is_some()
            && is_inert_literal(&prop.value)
            && sites
                .expressions
                .get(&prop.value.span())
                .is_some_and(|mutants| {
                    mutants
                        .iter()
                        .all(|mutant| is_inert_literal(&mutant.replacement))
                })
    })
}

pub fn wrap_observed_object<'a>(
    builder: &AstBuilder<'a>,
    object: Expression<'a>,
    field_mutants: Vec<(&'a str, MutantId, Expression<'a>)>,
    whole_ids: &[MutantId],
) -> Expression<'a> {
    let mut fields_array = ArenaVec::new_in(builder);
    for (key, id, replacement) in field_mutants {
        let key_expr = Expression::new_string_literal(SPAN, key, None, builder);
        let id_expr = switch::number_expr(id, builder);
        let tuple = Expression::new_array_expression(
            SPAN,
            ArenaVec::from_array_in(
                [
                    ArrayExpressionElement::from(key_expr),
                    ArrayExpressionElement::from(id_expr),
                    ArrayExpressionElement::from(replacement),
                ],
                builder,
            ),
            builder,
        );
        fields_array.push(ArrayExpressionElement::from(tuple));
    }
    let fields_expr = Expression::new_array_expression(SPAN, fields_array, builder);

    let mut whole_array = ArenaVec::new_in(builder);
    for &id in whole_ids {
        whole_array.push(ArrayExpressionElement::from(switch::number_expr(
            id, builder,
        )));
    }
    let whole_expr = Expression::new_array_expression(SPAN, whole_array, builder);

    switch::literal(object, fields_expr, whole_expr, builder)
}

pub fn collect_inert_field_mutants<'a>(
    allocator: &'a Allocator,
    object: &ObjectExpression<'a>,
    sites: &SiteTable<'a>,
) -> Vec<(&'a str, MutantId, Expression<'a>)> {
    let mut collected = vec![];
    for property in &object.properties {
        let ObjectPropertyKind::ObjectProperty(prop) = property else {
            continue;
        };
        let Some(key) = static_property_key(prop) else {
            continue;
        };
        if !is_inert_literal(&prop.value) {
            continue;
        }
        let Some(mutants) = sites.expressions.get(&prop.value.span()) else {
            continue;
        };
        if !mutants
            .iter()
            .all(|mutant| is_inert_literal(&mutant.replacement))
        {
            continue;
        }
        for mutant in mutants {
            collected.push((key, mutant.id, mutant.replacement.clone_in(allocator)));
        }
    }
    collected
}

pub fn whole_object_mutant_ids(mutants: Option<&[ExpressionMutant<'_>]>) -> Vec<MutantId> {
    mutants
        .into_iter()
        .flatten()
        .filter(|mutant| matches!(mutant.replacement, Expression::ObjectExpression(ref obj) if obj.properties.is_empty()))
        .map(|mutant| mutant.id)
        .collect()
}
