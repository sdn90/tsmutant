use oxc::ast::ast::{
    Argument, CallExpression, ExportAllDeclaration, ExportFromDeclaration, Expression,
    IdentifierName, IdentifierReference, ImportDeclaration, ImportExpression, ImportMeta, Program,
    StringLiteral, TemplateElement,
};
use oxc::ast_visit::{VisitJs, walk_js};
use oxc::semantic::Scoping;

const CALLS_THAT_LOAD_A_MODULE: [&str; 4] = ["mock", "doMock", "importActual", "importMock"];
const ENVIRONMENT_NAME: &str = "process";
const NAMES_THAT_REACH_OUTSIDE: [&str; 13] = [
    "fetch",
    "WebSocket",
    "EventSource",
    "getBuiltinModule",
    "binding",
    "_linkedBinding",
    "dlopen",
    "loadEnvFile",
    "getReport",
    "availableMemory",
    "constrainedMemory",
    "hardwareConcurrency",
    "toMatchFileSnapshot",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleReferences {
    pub specifiers: Vec<String>,
    pub has_computed_import: bool,
    pub has_call_that_loads_a_module: bool,
    pub uses_environment: bool,
    pub name_that_reaches_outside: Option<&'static str>,
}

pub fn module_references(program: &Program<'_>, scoping: &Scoping) -> ModuleReferences {
    let mut visitor = ReferenceVisitor {
        scoping,
        found: ModuleReferences::default(),
    };
    visitor.visit_program(program);
    visitor.found
}

struct ReferenceVisitor<'s> {
    scoping: &'s Scoping,
    found: ModuleReferences,
}

impl ReferenceVisitor<'_> {
    fn is_commonjs_require(&self, callee: &Expression<'_>) -> bool {
        let Expression::Identifier(identifier) = callee else {
            return false;
        };
        let symbol = identifier
            .reference_id
            .get()
            .and_then(|reference| self.scoping.get_reference(reference).symbol_id());
        identifier.name == "require" && symbol.is_none()
    }
}

impl ModuleReferences {
    fn add_specifier(&mut self, source: &StringLiteral<'_>) {
        if let Some(specifier) = source.value.as_str()
            && !self.specifiers.iter().any(|known| known == specifier)
        {
            self.specifiers.push(specifier.into());
        }
    }

    fn note_name(&mut self, name: &str) {
        self.uses_environment |= name == ENVIRONMENT_NAME;
        if let Some(outside) = NAMES_THAT_REACH_OUTSIDE
            .into_iter()
            .find(|outside| *outside == name)
        {
            self.name_that_reaches_outside.get_or_insert(outside);
        }
    }
}

impl<'a> VisitJs<'a> for ReferenceVisitor<'_> {
    fn visit_import_declaration(&mut self, import: &ImportDeclaration<'a>) {
        self.found.add_specifier(&import.source);
        for specifier in import.specifiers.iter().flatten() {
            self.visit_import_declaration_specifier(specifier);
        }
    }

    fn visit_export_from_declaration(&mut self, export: &ExportFromDeclaration<'a>) {
        self.found.add_specifier(&export.source);
        self.visit_export_specifiers(&export.specifiers);
    }

    fn visit_export_all_declaration(&mut self, export: &ExportAllDeclaration<'a>) {
        self.found.add_specifier(&export.source);
    }

    fn visit_import_expression(&mut self, import: &ImportExpression<'a>) {
        match &import.source {
            Expression::StringLiteral(source) => self.found.add_specifier(source),
            _ => self.found.has_computed_import = true,
        }
        walk_js::walk_import_expression(self, import);
    }

    fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
        self.found.has_call_that_loads_a_module |= call
            .callee
            .as_member_expression()
            .and_then(|callee| callee.static_property_name())
            .is_some_and(|name| CALLS_THAT_LOAD_A_MODULE.iter().any(|call| name == *call));
        if self.is_commonjs_require(&call.callee) {
            match call.arguments.as_slice() {
                [Argument::StringLiteral(source)] => self.found.add_specifier(source),
                _ => self.found.has_computed_import = true,
            }
        }
        if call.callee.as_member_expression().is_some_and(|member| {
            member
                .static_property_name()
                .is_some_and(|name| name == "resolve")
                && self.is_commonjs_require(member.object())
        }) {
            self.found
                .name_that_reaches_outside
                .get_or_insert("require.resolve");
        }
        walk_js::walk_call_expression(self, call);
    }

    fn visit_import_meta(&mut self, _: &ImportMeta) {
        self.found.uses_environment = true;
    }

    fn visit_identifier_reference(&mut self, identifier: &IdentifierReference<'a>) {
        self.found.note_name(identifier.name.as_str());
    }

    fn visit_identifier_name(&mut self, identifier: &IdentifierName<'a>) {
        self.found.note_name(identifier.name.as_str());
    }

    fn visit_template_element(&mut self, element: &TemplateElement<'a>) {
        if let Some(text) = element.value.cooked.as_ref().and_then(|text| text.as_str()) {
            self.found.note_name(text);
        }
    }

    fn visit_string_literal(&mut self, literal: &StringLiteral<'a>) {
        if let Some(text) = literal.value.as_str() {
            self.found.note_name(text);
        }
    }
}
