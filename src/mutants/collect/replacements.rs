use oxc::allocator::{Allocator, ArenaBox, ArenaVec, CloneIn, GetAllocator};
use oxc::ast::ast::*;
use oxc::ast::builder::{AstBuilder, GetAstBuilder};
use oxc::span::{ContentEq, GetSpan, SPAN, Span};
use oxc::str::{JSStr, Str};

use crate::mutants::collect::operators::{
    MethodChange, changed_method, is_text, swapped_assignment, swapped_binary, swapped_logical,
};
use crate::mutants::collect::regex::mutated_patterns;
use crate::mutants::site::Mutator;
use crate::mutants::spine;

const FILLED_TEXT: &str = "Stryker was here!";
const FILLED_ELEMENT: &str = "Stryker was here";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role<'e> {
    Value,
    IfTest,
    LoopTest,
    OperandOf(LogicalOperator),
    ArrowBody,
    RegexSource { flags: &'e str },
    ChainLink,
    StaticText,
    DeleteOperand,
    TypeofOperand { whole: Span },
}

type Replacement<'a> = (Mutator, Expression<'a>);

pub struct Replacer<'a> {
    pub allocator: &'a Allocator,
    pub builder: AstBuilder<'a>,
}

impl<'a> Replacer<'a> {
    pub fn replacements(&self, original: &Expression<'a>, role: Role<'_>) -> Vec<Replacement<'a>> {
        let mut found = vec![];
        if role == Role::StaticText && is_text(original) {
            return found;
        }
        if role == Role::ArrowBody {
            let undefined = Expression::new_identifier(original.span(), "undefined", self);
            found.push((Mutator::ArrowFunction, undefined));
        }
        for constant in boolean_constants(original, role) {
            let constant = Expression::new_boolean_literal(original.span(), *constant, self);
            found.push((Mutator::ConditionalExpression, constant));
        }
        if let Role::RegexSource { flags } = role
            && let Expression::StringLiteral(text) = original
            && let Some(pattern) = text.value.as_str()
        {
            for mutated in mutated_patterns(pattern, flags) {
                let mutated = JSStr::from_str_in(&mutated, self);
                let mutated = Expression::new_string_literal(original.span(), mutated, None, self);
                found.push((Mutator::Regex, mutated));
            }
        }
        if role != Role::ChainLink || !spine::is_link(original) {
            self.own_replacements(original, &mut found);
        }
        found.retain(|(_, expression)| {
            !expression.content_eq(original)
                && !is_anonymous_function(expression)
                && !(role == Role::DeleteOperand
                    && (is_bare_name(expression) || is_private_member(expression)))
        });
        found
    }

    fn own_replacements(&self, original: &Expression<'a>, found: &mut Vec<Replacement<'a>>) {
        let span = original.span();
        match original {
            Expression::BinaryExpression(binary) => {
                for (mutator, operator) in swapped_binary(binary) {
                    let mut swapped = binary.clone_in(self.allocator);
                    swapped.operator = operator;
                    found.push((mutator, Expression::BinaryExpression(swapped)));
                }
            }
            Expression::LogicalExpression(logical) => {
                let mut swapped = logical.clone_in(self.allocator);
                swapped.operator = swapped_logical(logical.operator);
                found.push((
                    Mutator::LogicalOperator,
                    Expression::LogicalExpression(swapped),
                ));
            }
            Expression::AssignmentExpression(assignment) => {
                if let Some(operator) = swapped_assignment(assignment.operator)
                    && (assignment.operator.is_logical() || !is_text(&assignment.right))
                {
                    let mut swapped = assignment.clone_in(self.allocator);
                    swapped.operator = operator;
                    let swapped = Expression::AssignmentExpression(swapped);
                    found.push((Mutator::AssignmentOperator, swapped));
                }
            }
            Expression::UpdateExpression(update) => {
                let mut swapped = update.clone_in(self.allocator);
                swapped.operator = match update.operator {
                    UpdateOperator::Increment => UpdateOperator::Decrement,
                    UpdateOperator::Decrement => UpdateOperator::Increment,
                };
                found.push((
                    Mutator::UpdateOperator,
                    Expression::UpdateExpression(swapped),
                ));
            }
            Expression::UnaryExpression(unary) => found.extend(self.unary(unary)),
            Expression::BooleanLiteral(literal) => {
                let negated = Expression::new_boolean_literal(span, !literal.value, self);
                found.push((Mutator::BooleanLiteral, negated));
            }
            Expression::StringLiteral(literal) => {
                let text = if literal.value.as_bytes().is_empty() {
                    FILLED_TEXT
                } else {
                    ""
                };
                let text = Expression::new_string_literal(span, text, None, self);
                found.push((Mutator::StringLiteral, text));
            }
            Expression::TemplateLiteral(template) => {
                let template =
                    Expression::TemplateLiteral(ArenaBox::new_in(self.template(template), self));
                found.push((Mutator::StringLiteral, template));
            }
            Expression::TaggedTemplateExpression(tagged) => {
                let mut mutated = tagged.clone_in(self.allocator);
                mutated.quasi = self.template(&tagged.quasi);
                let mutated = Expression::TaggedTemplateExpression(mutated);
                found.push((Mutator::StringLiteral, mutated));
            }
            Expression::RegExpLiteral(literal) => {
                let flags = literal.regex.flags.to_string();
                for pattern in mutated_patterns(&literal.regex.pattern.text, &flags) {
                    let text = Str::from_str_in(&pattern, self);
                    let pattern = RegExpPattern {
                        text,
                        pattern: None,
                    };
                    let regex = RegExp {
                        pattern,
                        flags: literal.regex.flags,
                    };
                    let regex = Expression::new_reg_exp_literal(span, regex, None, self);
                    found.push((Mutator::Regex, regex));
                }
            }
            Expression::ArrayExpression(array) => {
                let mut elements = ArenaVec::new_in(self);
                if array.elements.is_empty() {
                    let filled = Expression::new_string_literal(SPAN, FILLED_ELEMENT, None, self);
                    elements.push(ArrayExpressionElement::from(filled));
                }
                let array = Expression::new_array_expression(span, elements, self);
                found.push((Mutator::ArrayDeclaration, array));
            }
            Expression::ObjectExpression(_) => {
                let empty = Expression::new_object_expression(span, [], self);
                found.push((Mutator::ObjectLiteral, empty));
            }
            Expression::NewExpression(new) if is_array_constructor(&new.callee) => {
                let mut mutated = new.clone_in(self.allocator);
                mutated.arguments = self.other_array_arguments(&new.arguments);
                found.push((
                    Mutator::ArrayDeclaration,
                    Expression::NewExpression(mutated),
                ));
            }
            Expression::CallExpression(_) => found.extend(self.link(original)),
            Expression::ChainExpression(chain) => found.extend(self.chain(chain)),
            _ => {}
        }
    }

    fn unary(&self, unary: &UnaryExpression<'a>) -> Option<Replacement<'a>> {
        let operand = || unary.argument.clone_in(self.allocator);
        let signed =
            |operator| Expression::new_unary_expression(unary.span, operator, operand(), self);
        match unary.operator {
            UnaryOperator::LogicalNot => Some((Mutator::BooleanLiteral, operand())),
            UnaryOperator::BitwiseNot => Some((Mutator::UnaryOperator, operand())),
            UnaryOperator::UnaryPlus => {
                Some((Mutator::UnaryOperator, signed(UnaryOperator::UnaryNegation)))
            }
            UnaryOperator::UnaryNegation => {
                Some((Mutator::UnaryOperator, signed(UnaryOperator::UnaryPlus)))
            }
            UnaryOperator::Typeof | UnaryOperator::Void | UnaryOperator::Delete => None,
        }
    }

    fn template(&self, template: &TemplateLiteral<'a>) -> TemplateLiteral<'a> {
        let is_empty = matches!(template.quasis.as_slice(), [only] if only.value.raw.is_empty());
        let text = if is_empty { FILLED_TEXT } else { "" };
        let value = TemplateElementValue {
            raw: text.into(),
            cooked: Some(text.into()),
        };
        let quasi = TemplateElement::new(SPAN, value, true, self);
        TemplateLiteral::new(template.span, [quasi], [], self)
    }

    fn other_array_arguments(
        &self,
        arguments: &ArenaVec<'a, Argument<'a>>,
    ) -> ArenaVec<'a, Argument<'a>> {
        let mut mutated = ArenaVec::new_in(self);
        if arguments.is_empty() {
            mutated.push(Argument::from(Expression::new_array_expression(
                SPAN,
                [],
                self,
            )));
        }
        mutated
    }

    fn link(&self, link: &Expression<'a>) -> Vec<Replacement<'a>> {
        let mut found = vec![];
        if let Expression::CallExpression(call) = link {
            if is_array_constructor(&call.callee) {
                let mut mutated = call.clone_in(self.allocator);
                mutated.arguments = self.other_array_arguments(&call.arguments);
                found.push((
                    Mutator::ArrayDeclaration,
                    Expression::CallExpression(mutated),
                ));
            }
            found.extend(
                self.method(call)
                    .map(|call| (Mutator::MethodExpression, call)),
            );
        }
        found.extend(
            self.required(link)
                .map(|link| (Mutator::OptionalChaining, link)),
        );
        found
    }

    fn method(&self, call: &CallExpression<'a>) -> Option<Expression<'a>> {
        let Expression::StaticMemberExpression(member) = &call.callee else {
            return None;
        };
        match changed_method(&member.property.name)? {
            MethodChange::RemoveCall => (!matches!(member.object, Expression::Super(_)))
                .then(|| member.object.clone_in(self.allocator)),
            MethodChange::Rename(name) => {
                let mut member = member.clone_in(self.allocator);
                member.property.name = name.into();
                let mut call = call.clone_in(self.allocator);
                call.callee = Expression::StaticMemberExpression(member);
                Some(Expression::CallExpression(ArenaBox::new_in(call, self)))
            }
        }
    }

    fn required(&self, link: &Expression<'a>) -> Option<Expression<'a>> {
        if !is_optional(link) {
            return None;
        }
        let mut required = link.clone_in(self.allocator);
        match &mut required {
            Expression::CallExpression(call) => call.optional = false,
            Expression::StaticMemberExpression(member) => member.optional = false,
            Expression::ComputedMemberExpression(member) => member.optional = false,
            Expression::PrivateFieldExpression(member) => member.optional = false,
            _ => return None,
        }
        Some(required)
    }

    fn chain(&self, chain: &ChainExpression<'a>) -> Vec<Replacement<'a>> {
        let spine = Expression::from(chain.expression.clone_in(self.allocator));
        let mut found = vec![];
        let mut depth = 0;
        let mut link = &spine;
        while let Some(target) = spine::link_target(link) {
            for (mutator, replacement) in self.link(link) {
                let mut mutated = spine.clone_in(self.allocator);
                *link_at(&mut mutated, depth) = replacement;
                found.push((mutator, self.close_chain(chain, mutated)));
            }
            depth += 1;
            link = target;
        }
        found
    }

    fn close_chain(&self, chain: &ChainExpression<'a>, spine: Expression<'a>) -> Expression<'a> {
        let mut links = std::iter::successors(Some(&spine), |link| spine::link_target(link));
        if !links.any(is_optional) {
            return spine;
        }
        let element = spine
            .into_chain_element()
            .expect("an optional spine starts with a link");
        Expression::new_chain_expression(chain.span, element, self)
    }
}

impl<'a> GetAllocator<'a> for Replacer<'a> {
    fn allocator(&self) -> &'a Allocator {
        self.allocator
    }
}

impl<'a> GetAstBuilder<'a> for Replacer<'a> {
    type Builder = AstBuilder<'a>;

    fn builder(&self) -> &AstBuilder<'a> {
        &self.builder
    }
}

fn link_at<'e, 'a>(spine: &'e mut Expression<'a>, depth: usize) -> &'e mut Expression<'a> {
    match depth {
        0 => spine,
        _ => link_at(
            spine::link_target_mut(spine).expect("the depth is inside the spine"),
            depth - 1,
        ),
    }
}

fn is_optional(link: &Expression<'_>) -> bool {
    match link {
        Expression::CallExpression(call) => call.optional,
        Expression::StaticMemberExpression(member) => member.optional,
        Expression::ComputedMemberExpression(member) => member.optional,
        Expression::PrivateFieldExpression(member) => member.optional,
        _ => false,
    }
}

fn is_array_constructor(callee: &Expression<'_>) -> bool {
    matches!(callee, Expression::Identifier(identifier) if identifier.name == "Array")
}

pub fn is_bare_name(expression: &Expression<'_>) -> bool {
    matches!(expression.get_inner_expression(), Expression::Identifier(_))
}

fn is_private_member(expression: &Expression<'_>) -> bool {
    match expression.get_inner_expression() {
        Expression::PrivateFieldExpression(_) => true,
        Expression::ChainExpression(chain) => match &chain.expression {
            ChainElement::PrivateFieldExpression(_) => true,
            ChainElement::TSNonNullExpression(non_null) => is_private_member(&non_null.expression),
            _ => false,
        },
        _ => false,
    }
}

fn is_anonymous_function(expression: &Expression<'_>) -> bool {
    match expression.get_inner_expression() {
        Expression::ArrowFunctionExpression(_) => true,
        Expression::FunctionExpression(function) => function.id.is_none(),
        Expression::ClassExpression(class) => class.id.is_none(),
        _ => false,
    }
}

fn boolean_constants(original: &Expression<'_>, role: Role<'_>) -> &'static [bool] {
    let has_boolean_operator = match original {
        Expression::BinaryExpression(binary) => {
            binary.operator.is_equality() || binary.operator.is_compare()
        }
        Expression::LogicalExpression(logical) => logical.operator != LogicalOperator::Coalesce,
        _ => false,
    };
    match role {
        Role::LoopTest => &[false],
        Role::IfTest => &[true, false],
        _ if !has_boolean_operator => &[],
        Role::OperandOf(LogicalOperator::Or) => &[false],
        Role::OperandOf(LogicalOperator::And) => &[true],
        _ => &[true, false],
    }
}
