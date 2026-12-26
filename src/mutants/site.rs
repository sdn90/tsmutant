use std::collections::HashMap;
use std::fmt;

use oxc::ast::ast::{BinaryOperator, Expression};
use oxc::span::Span;

use crate::mutants::id::MutantId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mutator {
    ArithmeticOperator,
    ArrayDeclaration,
    ArrowFunction,
    AssignmentOperator,
    BitwiseOperator,
    BlockStatement,
    BooleanLiteral,
    CallExpression,
    ConditionalExpression,
    EqualityOperator,
    LogicalOperator,
    MethodExpression,
    ObjectLiteral,
    OptionalChaining,
    Regex,
    StringLiteral,
    UnaryOperator,
    UpdateOperator,
}

impl fmt::Display for Mutator {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, formatter)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SiteKind {
    Value,
    ChainRoot,
    ArrowBody,
    Removal(RemovalKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RemovalKind {
    FunctionBody,
    Block,
    Statement,
    CaseBody,
    AbsentLoopTest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mutant {
    pub id: MutantId,
    pub mutator: Mutator,
    pub site: SiteKind,
    pub span: Span,
    pub replacement: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shadow {
    Operator(BinaryOperator),
    Constant(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    AlwaysDiffers,
    Operands(Shadow),
    Truth(bool),
}

#[derive(Debug)]
pub struct ExpressionMutant<'a> {
    pub id: MutantId,
    pub node: Span,
    pub replacement: Expression<'a>,
    pub comparison: Comparison,
}

#[derive(Debug, Default)]
pub struct SiteTable<'a> {
    pub mutants: Vec<Mutant>,
    pub expressions: HashMap<Span, Vec<ExpressionMutant<'a>>>,
    pub removals: HashMap<(RemovalKind, Span), MutantId>,
}
