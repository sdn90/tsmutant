use oxc::ast::ast::{
    AssignmentOperator, BinaryExpression, BinaryOperator, Expression, LogicalOperator,
};

use crate::mutants::site::Mutator;

pub fn swapped_binary(binary: &BinaryExpression<'_>) -> Vec<(Mutator, BinaryOperator)> {
    use BinaryOperator::*;
    use Mutator::{ArithmeticOperator, BitwiseOperator, EqualityOperator};
    let (mutator, swaps): (_, &[_]) = match binary.operator {
        Addition => (ArithmeticOperator, &[Subtraction]),
        Subtraction => (ArithmeticOperator, &[Addition]),
        Multiplication => (ArithmeticOperator, &[Division]),
        Division => (ArithmeticOperator, &[Multiplication]),
        Remainder => (ArithmeticOperator, &[Multiplication]),
        BitwiseAnd => (BitwiseOperator, &[BitwiseOR]),
        BitwiseOR => (BitwiseOperator, &[BitwiseAnd]),
        BitwiseXOR => (BitwiseOperator, &[BitwiseAnd]),
        ShiftLeft => (BitwiseOperator, &[ShiftRight]),
        ShiftRight => (BitwiseOperator, &[ShiftLeft]),
        ShiftRightZeroFill => (BitwiseOperator, &[ShiftRight]),
        LessThan => (EqualityOperator, &[LessEqualThan, GreaterEqualThan]),
        LessEqualThan => (EqualityOperator, &[LessThan, GreaterThan]),
        GreaterThan => (EqualityOperator, &[GreaterEqualThan, LessEqualThan]),
        GreaterEqualThan => (EqualityOperator, &[GreaterThan, LessThan]),
        Equality => (EqualityOperator, &[Inequality]),
        Inequality => (EqualityOperator, &[Equality]),
        StrictEquality => (EqualityOperator, &[StrictInequality]),
        StrictInequality => (EqualityOperator, &[StrictEquality]),
        Exponential | In | Instanceof => return vec![],
    };
    if mutator == ArithmeticOperator && joins_text(binary) {
        return vec![];
    }
    swaps.iter().map(|&operator| (mutator, operator)).collect()
}

fn joins_text(binary: &BinaryExpression<'_>) -> bool {
    let nearest_left = match &binary.left {
        Expression::BinaryExpression(left) => &left.right,
        left => left,
    };
    is_text(&binary.right) || is_text(nearest_left)
}

pub fn is_text(expression: &Expression<'_>) -> bool {
    matches!(
        expression,
        Expression::StringLiteral(_) | Expression::TemplateLiteral(_)
    )
}

pub fn swapped_logical(operator: LogicalOperator) -> LogicalOperator {
    match operator {
        LogicalOperator::And => LogicalOperator::Or,
        LogicalOperator::Or | LogicalOperator::Coalesce => LogicalOperator::And,
    }
}

pub fn swapped_assignment(operator: AssignmentOperator) -> Option<AssignmentOperator> {
    use AssignmentOperator::*;
    Some(match operator {
        Addition => Subtraction,
        Subtraction => Addition,
        Multiplication => Division,
        Division => Multiplication,
        Remainder => Multiplication,
        ShiftLeft => ShiftRight,
        ShiftRight => ShiftLeft,
        ShiftRightZeroFill => ShiftRight,
        BitwiseAnd => BitwiseOR,
        BitwiseOR => BitwiseAnd,
        BitwiseXOR => BitwiseAnd,
        LogicalAnd => LogicalOr,
        LogicalOr => LogicalAnd,
        LogicalNullish => LogicalAnd,
        Assign | Exponential => return None,
    })
}

pub enum MethodChange {
    Rename(&'static str),
    RemoveCall,
}

pub fn changed_method(name: &str) -> Option<MethodChange> {
    use MethodChange::{RemoveCall, Rename};
    Some(match name {
        "charAt" | "filter" | "reverse" | "slice" | "sort" | "substr" | "substring" | "trim" => {
            RemoveCall
        }
        "endsWith" => Rename("startsWith"),
        "startsWith" => Rename("endsWith"),
        "every" => Rename("some"),
        "some" => Rename("every"),
        "toLocaleLowerCase" => Rename("toLocaleUpperCase"),
        "toLocaleUpperCase" => Rename("toLocaleLowerCase"),
        "toLowerCase" => Rename("toUpperCase"),
        "toUpperCase" => Rename("toLowerCase"),
        "trimEnd" => Rename("trimStart"),
        "trimStart" => Rename("trimEnd"),
        "min" => Rename("max"),
        "max" => Rename("min"),
        "setDate" => Rename("setTime"),
        "setTime" => Rename("setDate"),
        "setFullYear" => Rename("setMonth"),
        "setMonth" => Rename("setFullYear"),
        "setHours" => Rename("setMinutes"),
        "setMinutes" => Rename("setHours"),
        "setSeconds" => Rename("setMilliseconds"),
        "setMilliseconds" => Rename("setSeconds"),
        "setUTCDate" => Rename("setTime"),
        "setUTCFullYear" => Rename("setUTCMonth"),
        "setUTCMonth" => Rename("setUTCFullYear"),
        "setUTCHours" => Rename("setUTCMinutes"),
        "setUTCMinutes" => Rename("setUTCHours"),
        "setUTCSeconds" => Rename("setUTCMilliseconds"),
        "setUTCMilliseconds" => Rename("setUTCSeconds"),
        _ => return None,
    })
}
