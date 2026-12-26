use oxc::ast::ast::{ChainElement, Expression};

pub fn is_link(expression: &Expression<'_>) -> bool {
    link_target(expression).is_some()
}

pub fn link_target<'e, 'a>(link: &'e Expression<'a>) -> Option<&'e Expression<'a>> {
    match link {
        Expression::CallExpression(call) => Some(&call.callee),
        Expression::StaticMemberExpression(member) => Some(&member.object),
        Expression::ComputedMemberExpression(member) => Some(&member.object),
        Expression::PrivateFieldExpression(member) => Some(&member.object),
        Expression::TSNonNullExpression(non_null) => Some(&non_null.expression),
        _ => None,
    }
}

pub fn link_target_mut<'e, 'a>(link: &'e mut Expression<'a>) -> Option<&'e mut Expression<'a>> {
    match link {
        Expression::CallExpression(call) => Some(&mut call.callee),
        Expression::StaticMemberExpression(member) => Some(&mut member.object),
        Expression::ComputedMemberExpression(member) => Some(&mut member.object),
        Expression::PrivateFieldExpression(member) => Some(&mut member.object),
        Expression::TSNonNullExpression(non_null) => Some(&mut non_null.expression),
        _ => None,
    }
}

pub fn chain_target_mut<'e, 'a>(element: &'e mut ChainElement<'a>) -> &'e mut Expression<'a> {
    match element {
        ChainElement::CallExpression(call) => &mut call.callee,
        ChainElement::StaticMemberExpression(member) => &mut member.object,
        ChainElement::ComputedMemberExpression(member) => &mut member.object,
        ChainElement::PrivateFieldExpression(member) => &mut member.object,
        ChainElement::TSNonNullExpression(non_null) => &mut non_null.expression,
    }
}
