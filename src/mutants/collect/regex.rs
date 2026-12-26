use oxc::allocator::Allocator;
use oxc::regular_expression::ast::*;
use oxc::regular_expression::{LiteralParser, Options};
use oxc::span::Span;

const EMPTY_PATTERN: &str = "(?:)";

pub fn mutated_patterns(pattern: &str, flags: &str) -> Vec<String> {
    let allocator = Allocator::default();
    let Some(parsed) = parse_pattern(&allocator, pattern, flags) else {
        return vec![];
    };
    let mut edits = Edits {
        pattern,
        mutated: vec![],
    };
    edits.disjunction(&parsed.body);
    edits
        .mutated
        .retain(|mutated| parse_pattern(&Allocator::default(), mutated, flags).is_some());
    edits.mutated
}

fn parse_pattern<'a>(
    allocator: &'a Allocator,
    pattern: &'a str,
    flags: &str,
) -> Option<Pattern<'a>> {
    LiteralParser::new(allocator, pattern, Some(flags), Options::default())
        .parse()
        .ok()
}

struct Edits<'p> {
    pattern: &'p str,
    mutated: Vec<String>,
}

impl Edits<'_> {
    fn replace(&mut self, span: Span, text: &str) {
        let before = &self.pattern[..span.start as usize];
        let after = &self.pattern[span.end as usize..];
        let mutated = format!("{before}{text}{after}");
        self.mutated.push(if mutated.is_empty() {
            EMPTY_PATTERN.into()
        } else {
            mutated
        });
    }

    fn insert(&mut self, position: u32, text: &str) {
        self.replace(Span::empty(position), text);
    }

    fn disjunction(&mut self, disjunction: &Disjunction<'_>) {
        for term in disjunction
            .body
            .iter()
            .flat_map(|alternative| &alternative.body)
        {
            self.term(term);
        }
    }

    fn term(&mut self, term: &Term<'_>) {
        match term {
            Term::BoundaryAssertion(boundary) => {
                use BoundaryAssertionKind::{End, Start};
                if matches!(boundary.kind, Start | End) {
                    self.replace(boundary.span, "");
                }
            }
            Term::LookAroundAssertion(look_around) => {
                let start = look_around.span.start;
                match look_around.kind {
                    LookAroundAssertionKind::Lookahead => {
                        self.replace(Span::sized(start, 3), "(?!");
                    }
                    LookAroundAssertionKind::NegativeLookahead => {
                        self.replace(Span::sized(start, 3), "(?=");
                    }
                    LookAroundAssertionKind::Lookbehind => {
                        self.replace(Span::sized(start, 4), "(?<!");
                    }
                    LookAroundAssertionKind::NegativeLookbehind => {
                        self.replace(Span::sized(start, 4), "(?<=");
                    }
                }
                self.disjunction(&look_around.body);
            }
            Term::Quantifier(quantifier) => {
                let body_end = term_span(&quantifier.body).end;
                self.replace(Span::new(body_end, quantifier.span.end), "");
                self.term(&quantifier.body);
            }
            Term::CharacterClassEscape(escape) => self.class_escape(escape),
            Term::UnicodePropertyEscape(escape) => self.property_escape(escape),
            Term::CharacterClass(class) => self.class(class),
            Term::CapturingGroup(group) => self.disjunction(&group.body),
            Term::IgnoreGroup(group) => self.disjunction(&group.body),
            Term::Character(_)
            | Term::Dot(_)
            | Term::IndexedReference(_)
            | Term::NamedReference(_) => {}
        }
    }

    fn class_escape(&mut self, escape: &CharacterClassEscape) {
        use CharacterClassEscapeKind::{D, NegativeD, NegativeS, NegativeW, S, W};
        let negated = match escape.kind {
            D => r"\D",
            NegativeD => r"\d",
            S => r"\S",
            NegativeS => r"\s",
            W => r"\W",
            NegativeW => r"\w",
        };
        self.replace(escape.span, negated);
    }

    fn property_escape(&mut self, escape: &UnicodePropertyEscape<'_>) {
        let negated = if escape.negative { r"\p" } else { r"\P" };
        self.replace(Span::sized(escape.span.start, 2), negated);
    }

    fn class(&mut self, class: &CharacterClass<'_>) {
        let inside = class.span.start + 1;
        if class.negative {
            self.replace(Span::sized(inside, 1), "");
        } else {
            self.insert(inside, "^");
        }
        for content in &class.body {
            match content {
                CharacterClassContents::CharacterClassEscape(escape) => self.class_escape(escape),
                CharacterClassContents::UnicodePropertyEscape(escape) => {
                    self.property_escape(escape);
                }
                CharacterClassContents::NestedCharacterClass(nested) => self.class(nested),
                CharacterClassContents::CharacterClassRange(_)
                | CharacterClassContents::Character(_)
                | CharacterClassContents::ClassStringDisjunction(_) => {}
            }
        }
    }
}

fn term_span(term: &Term<'_>) -> Span {
    match term {
        Term::BoundaryAssertion(term) => term.span,
        Term::LookAroundAssertion(term) => term.span,
        Term::Quantifier(term) => term.span,
        Term::Character(term) => term.span,
        Term::Dot(term) => term.span,
        Term::CharacterClassEscape(term) => term.span,
        Term::UnicodePropertyEscape(term) => term.span,
        Term::CharacterClass(term) => term.span,
        Term::CapturingGroup(term) => term.span,
        Term::IgnoreGroup(term) => term.span,
        Term::IndexedReference(term) => term.span,
        Term::NamedReference(term) => term.span,
    }
}
