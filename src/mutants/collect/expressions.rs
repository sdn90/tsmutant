use oxc::ast::ast::*;
use oxc::ast_visit::{VisitJs, walk_js};
use oxc::span::{GetSpan, Span};

use crate::mutants::collect::Collector;
use crate::mutants::collect::replacements::Role;

impl<'a> Collector<'a> {
    pub(super) fn visit_in_role(
        &mut self,
        expression: &Expression<'a>,
        role: Role<'_>,
        outer_root: Option<Span>,
    ) {
        let root = outer_root.unwrap_or(expression.span());
        self.mutate(expression, role, root);
        let link_role = if role == Role::ChainLink {
            Role::ChainLink
        } else {
            Role::Value
        };
        let wrapped_role = match role {
            Role::DeleteOperand | Role::TypeofOperand { .. } => role,
            _ => Role::Value,
        };
        let non_null_role = match role {
            Role::ChainLink => role,
            _ => wrapped_role,
        };
        match expression {
            Expression::ChainExpression(chain) => self.visit_chain(&chain.expression, root),
            Expression::CallExpression(call) => self.visit_call(call, link_role, root),
            Expression::StaticMemberExpression(member) => {
                self.visit_in_role(&member.object, link_role, Some(root));
            }
            Expression::PrivateFieldExpression(member) => {
                self.visit_in_role(&member.object, link_role, Some(root));
            }
            Expression::ComputedMemberExpression(member) => {
                self.visit_in_role(&member.object, link_role, Some(root));
                self.visit_expression(&member.expression);
            }
            Expression::TSNonNullExpression(non_null) => {
                self.visit_in_role(&non_null.expression, non_null_role, outer_root);
            }
            Expression::TSAsExpression(cast) => {
                self.visit_in_role(&cast.expression, wrapped_role, outer_root);
            }
            Expression::TSSatisfiesExpression(satisfies) => {
                self.visit_in_role(&satisfies.expression, wrapped_role, outer_root);
            }
            Expression::TSTypeAssertion(assertion) => {
                self.visit_in_role(&assertion.expression, wrapped_role, outer_root);
            }
            Expression::TSInstantiationExpression(instantiation) => {
                self.visit_in_role(&instantiation.expression, wrapped_role, outer_root);
            }
            Expression::NewExpression(new) => {
                self.visit_in_role(&new.callee, Role::Value, Some(root));
                self.visit_new_arguments(new);
            }
            Expression::TaggedTemplateExpression(tagged) => {
                self.visit_in_role(&tagged.tag, Role::Value, Some(root));
                self.visit_expressions(&tagged.quasi.expressions);
            }
            Expression::UnaryExpression(unary) if unary.operator == UnaryOperator::Delete => {
                self.visit_in_role(&unary.argument, Role::DeleteOperand, Some(root));
            }
            Expression::UnaryExpression(unary) if unary.operator == UnaryOperator::Typeof => {
                self.visit_in_role(&unary.argument, Role::TypeofOperand { whole: root }, None);
            }
            Expression::LogicalExpression(logical) => {
                let operand = Role::OperandOf(logical.operator);
                self.visit_in_role(&logical.left, operand, None);
                self.visit_in_role(&logical.right, operand, None);
            }
            Expression::ImportExpression(import) => {
                self.visit_in_role(&import.source, Role::StaticText, None);
            }
            _ => walk_js::walk_expression(self, expression),
        }
    }

    fn visit_chain(&mut self, element: &ChainElement<'a>, root: Span) {
        match element {
            ChainElement::CallExpression(call) => self.visit_call(call, Role::ChainLink, root),
            ChainElement::StaticMemberExpression(member) => {
                self.visit_in_role(&member.object, Role::ChainLink, Some(root));
            }
            ChainElement::PrivateFieldExpression(member) => {
                self.visit_in_role(&member.object, Role::ChainLink, Some(root));
            }
            ChainElement::ComputedMemberExpression(member) => {
                self.visit_in_role(&member.object, Role::ChainLink, Some(root));
                self.visit_expression(&member.expression);
            }
            ChainElement::TSNonNullExpression(non_null) => {
                self.visit_in_role(&non_null.expression, Role::ChainLink, Some(root));
            }
        }
    }

    fn visit_call(&mut self, call: &CallExpression<'a>, link_role: Role<'_>, root: Span) {
        self.visit_in_role(&call.callee, link_role, Some(root));
        let takes_static_text = matches!(
            &call.callee,
            Expression::Identifier(callee) if callee.name == "require" || callee.name == "Symbol"
        );
        for argument in &call.arguments {
            match argument.as_expression() {
                Some(argument @ Expression::StringLiteral(_)) if takes_static_text => {
                    self.visit_in_role(argument, Role::StaticText, None);
                }
                _ => self.visit_argument(argument),
            }
        }
    }

    fn visit_new_arguments(&mut self, new: &NewExpression<'a>) {
        let builds_regex = matches!(
            &new.callee, Expression::Identifier(callee) if callee.name == "RegExp"
        );
        let mut arguments = new.arguments.iter();
        if builds_regex && let Some(source) = arguments.next() {
            let flags = match new.arguments.get(1) {
                Some(Argument::StringLiteral(flags)) => flags.value.as_str().unwrap_or(""),
                _ => "",
            };
            match source.as_expression() {
                Some(source) => self.visit_in_role(source, Role::RegexSource { flags }, None),
                None => self.visit_argument(source),
            }
        }
        for argument in arguments {
            self.visit_argument(argument);
        }
    }

    pub(super) fn visit_assigned_expression(&mut self, target: &Expression<'a>) {
        match target {
            Expression::TSAsExpression(cast) => self.visit_assigned_expression(&cast.expression),
            Expression::TSSatisfiesExpression(satisfies) => {
                self.visit_assigned_expression(&satisfies.expression);
            }
            Expression::TSNonNullExpression(non_null) => {
                self.visit_assigned_expression(&non_null.expression);
            }
            Expression::TSTypeAssertion(assertion) => {
                self.visit_assigned_expression(&assertion.expression);
            }
            reference => walk_js::walk_expression(self, reference),
        }
    }
}
