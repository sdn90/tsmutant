use std::collections::HashSet;

use oxc::ast::ast::*;
use oxc::ast_visit::VisitJs;
use oxc::syntax::scope::ScopeFlags;

pub fn declares_hoisted_name<'a>(statements: &[Statement<'a>]) -> bool {
    let mut hoisted = HoistedNames { found: false };
    for statement in statements {
        hoisted.visit_statement(statement);
    }
    hoisted.found
}

struct HoistedNames {
    found: bool,
}

impl<'a> VisitJs<'a> for HoistedNames {
    fn visit_variable_declaration(&mut self, declaration: &VariableDeclaration<'a>) {
        self.found |= declaration.kind == VariableDeclarationKind::Var;
    }

    fn visit_function(&mut self, function: &Function<'a>, _flags: ScopeFlags) {
        self.found |= function.r#type == FunctionType::FunctionDeclaration;
    }

    fn visit_expression(&mut self, _expression: &Expression<'a>) {}

    fn visit_class(&mut self, _class: &Class<'a>) {}
}

pub fn shares_declaration<'a>(cases: &[SwitchCase<'a>], index: usize) -> bool {
    let mut declared = Names::default();
    for statement in &cases[index].consequent {
        match statement {
            Statement::VariableDeclaration(declaration) => {
                for declarator in &declaration.declarations {
                    declared.visit_binding_pattern(&declarator.id);
                }
            }
            Statement::ClassDeclaration(class) => {
                if let Some(id) = &class.id {
                    declared.visit_binding_identifier(id);
                }
            }
            Statement::TSEnumDeclaration(declaration) => {
                declared.visit_binding_identifier(&declaration.id);
            }
            _ => {}
        }
    }
    let mut elsewhere = Names::default();
    for (position, case) in cases.iter().enumerate() {
        if let Some(test) = &case.test {
            elsewhere.visit_expression(test);
        }
        if position != index {
            elsewhere.visit_statements(&case.consequent);
        }
    }
    !declared.names.is_disjoint(&elsewhere.names)
}

#[derive(Default)]
struct Names<'a> {
    names: HashSet<Ident<'a>>,
}

impl<'a> VisitJs<'a> for Names<'a> {
    fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
        self.names.insert(identifier.name);
    }

    fn visit_binding_identifier(&mut self, identifier: &BindingIdentifier<'a>) {
        self.names.insert(identifier.name);
    }
}
