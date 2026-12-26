type Expected = &'static [(&'static str, &'static str)];

pub const SKIP_CASES: &[(&str, &str, Expected)] = &[
    (
        "a block with a var",
        "if (a) { var b; }",
        &[
            ("ConditionalExpression", "if (true) { var b; }"),
            ("ConditionalExpression", "if (false) { var b; }"),
        ],
    ),
    (
        "a block with a nested var",
        "{ for (var a of b) c = a; }",
        &[],
    ),
    (
        "a block with a hoisted function",
        "{ function a() {} }",
        &[],
    ),
    (
        "a block with a function expression",
        "{ a = function () {}; }",
        &[("BlockStatement", "{}")],
    ),
    (
        "a function body with a var",
        "function a() { var b; }",
        &[("BlockStatement", "function a() {}")],
    ),
    ("an empty function body", "function a() {}", &[]),
    (
        "a body that keeps its directives",
        "function a() { 'use strict'; b; }",
        &[("BlockStatement", "function a() { 'use strict'; }")],
    ),
    (
        "a body with only directives",
        "function a() { 'use strict'; }",
        &[],
    ),
    (
        "a derived constructor",
        "class A extends B { constructor() { super(); this.c = d; } }",
        &[],
    ),
    (
        "a base constructor inside a derived class",
        "class A extends B { constructor() { super(); this.c = class { constructor() { d; } }; } }",
        &[(
            "BlockStatement",
            "class A extends B { constructor() { super(); this.c = class { constructor() {} }; } }",
        )],
    ),
    (
        "the operand of delete",
        "delete a.b; delete a?.b;",
        &[("OptionalChaining", "delete a.b; delete a.b;")],
    ),
    (
        "an operand of delete that would become a bare name",
        "delete a.trim(); delete a?.trim(); delete (a.trim() as b)!; delete a!.trim(); delete !a; delete ~(<b>a);",
        &[(
            "OptionalChaining",
            "delete a.trim(); delete a.trim(); delete (a.trim() as b)!; delete a!.trim(); delete !a; delete ~(<b>a);",
        )],
    ),
    (
        "an operand of delete that would become a private member",
        "class A { #b; c() { delete this.#b.trim(); delete this?.#b.trim()!; delete this.#b.trim().d } }",
        &[
            ("BlockStatement", "class A { #b; c() {} }"),
            (
                "OptionalChaining",
                "class A { #b; c() { delete this.#b.trim(); delete this.#b.trim()!; delete this.#b.trim().d } }",
            ),
            (
                "MethodExpression",
                "class A { #b; c() { delete this.#b.trim(); delete this?.#b.trim()!; delete this.#b.d } }",
            ),
        ],
    ),
    (
        "an operand of delete that stays a property",
        "delete a.b.trim();",
        &[("MethodExpression", "delete a.b;")],
    ),
    (
        "a chain in parentheses",
        "x = (a?.b)();",
        &[("OptionalChaining", "x = (a.b)();")],
    ),
    (
        "a method on super",
        "class A extends B { c() { return super.trim(); } }",
        &[("BlockStatement", "class A extends B { c() {} }")],
    ),
    ("directives and loose text", "'use strict'; a; 'b';", &[]),
    (
        "keys",
        "x = { 'a': b, 'c'() {}, get 'd'() { return e; } }; class F { 'g' = h; }",
        &[
            ("ObjectLiteral", "x = {}; class F { 'g' = h; }"),
            (
                "BlockStatement",
                "x = { 'a': b, 'c'() {}, get 'd'() {} }; class F { 'g' = h; }",
            ),
        ],
    ),
    (
        "computed keys",
        "x = { ['a']: b, [`c`]: d, ['e' + f]: g };",
        &[
            ("ObjectLiteral", "x = {};"),
            ("StringLiteral", "x = { ['a']: b, [``]: d, ['e' + f]: g };"),
            ("StringLiteral", "x = { ['a']: b, [`c`]: d, ['' + f]: g };"),
        ],
    ),
    (
        "text in module syntax",
        "import { 'a' as b } from 'c' with { type: 'd' }; export { b as 'e' } from 'f'; export * from 'g'; import h = require('i');",
        &[],
    ),
    (
        "text for the loader",
        "a(import('b'), import(`c`), require('d'), Symbol('e'));",
        &[("CallExpression", ";")],
    ),
    (
        "types",
        "type A = 'b' | `c${string}` | 1 | true; interface B { 'c': 'd'; e: ['f']; } let g: { h: 'i' };",
        &[],
    ),
    ("type arguments", "x = a<'b', [1]>;", &[]),
    (
        "a constant enum value",
        "enum A { B = 1 + 2, C = 'd' }",
        &[],
    ),
    (
        "ambient code",
        "declare class A { b: 'c'; } declare function d(e: 'f'): void; declare const g: 'h'; declare module 'i' { const j = 'k'; } declare enum L { M = 1 + 2 }",
        &[],
    ),
    (
        "overloads and abstract members",
        "function a(b: 'c'): void; function a() {} abstract class D { abstract e(f: 'g'): void; }",
        &[],
    ),
    (
        "computed keys of members that exist only as types",
        "abstract class A { declare [`b`]: c; abstract [`d`]: c; abstract accessor [`e`]: c; abstract [`f`](): c; [`g`](): c; [`h`]: c; }",
        &[(
            "StringLiteral",
            "abstract class A { declare [`b`]: c; abstract [`d`]: c; abstract accessor [`e`]: c; abstract [`f`](): c; [`g`](): c; [``]: c; }",
        )],
    ),
    (
        "a function with direct eval, its nested functions and the module around it",
        "a(!b); const c = () => { eval('d'); return () => !b; }; function e() { return !b; } class f { g() { return !b; } h(i = eval('j')) { return !b; } }",
        &[
            (
                "BlockStatement",
                "a(!b); const c = () => { eval('d'); return () => !b; }; function e() {} class f { g() { return !b; } h(i = eval('j')) { return !b; } }",
            ),
            (
                "BooleanLiteral",
                "a(!b); const c = () => { eval('d'); return () => !b; }; function e() { return b; } class f { g() { return !b; } h(i = eval('j')) { return !b; } }",
            ),
            (
                "BlockStatement",
                "a(!b); const c = () => { eval('d'); return () => !b; }; function e() { return !b; } class f { g() {} h(i = eval('j')) { return !b; } }",
            ),
            (
                "BooleanLiteral",
                "a(!b); const c = () => { eval('d'); return () => !b; }; function e() { return !b; } class f { g() { return b; } h(i = eval('j')) { return !b; } }",
            ),
        ],
    ),
    (
        "direct eval through a cast",
        "function a() { return !(eval as b)('c'); }",
        &[],
    ),
    (
        "indirect eval",
        "a = !(0, eval)('b');",
        &[
            ("BooleanLiteral", "a = (0, eval)('b');"),
            ("StringLiteral", "a = !(0, eval)('');"),
        ],
    ),
    (
        "a decorator",
        "@a('b') class C { @d({ e: 1 + 2 }) f = g; }",
        &[],
    ),
    (
        "a cast",
        "x = (a + b) as c;",
        &[("ArithmeticOperator", "x = (a - b) as c;")],
    ),
    (
        "a case that shares a declaration",
        "switch (a) { case b: let c; case d: c; }",
        &[(
            "ConditionalExpression",
            "switch (a) { case b: let c; case d: }",
        )],
    ),
    ("a case with a var", "switch (a) { case b: var c; }", &[]),
    ("an empty case", "switch (a) { case b: }", &[]),
    (
        "text concatenation",
        "x = 'a' + b + c;",
        &[
            ("StringLiteral", "x = '' + b + c;"),
            ("ArithmeticOperator", "x = ('a' + b) - c;"),
        ],
    ),
    (
        "a statement with a mutant inside it",
        "a(b + c);",
        &[("ArithmeticOperator", "a(b - c);")],
    ),
    (
        "a super call statement",
        "class A extends B { constructor() { super(); } }",
        &[],
    ),
    (
        "a mutant equal to its original",
        "while (false) a;",
        &[("BooleanLiteral", "while (true) a;")],
    ),
    (
        "an arrow body that is undefined",
        "x = () => undefined;",
        &[],
    ),
    (
        "an arrow keeps its parameters and async",
        "x = async (a, { b }) => a;",
        &[("ArrowFunction", "x = async (a, { b }) => undefined;")],
    ),
    ("an exponent", "x = a ** b; x **= c;", &[]),
    (
        "operators with no mutator",
        "x = typeof a; x = void a; x = a in b; x = a instanceof b;",
        &[],
    ),
    (
        "an operand that would become a function",
        "x = !(() => {});",
        &[],
    ),
    (
        "a wrapped operand that would become a function or a class",
        "x = !((() => {}) as a)!; y = ~(<a>class {}); z = !(function () {} satisfies a);",
        &[],
    ),
    (
        "a wrapped operand with a name of its own",
        "x = !(function a() {} as b);",
        &[("BooleanLiteral", "x = (function a() {}) as b;")],
    ),
];

pub const REGEX_CASES: &[(&str, &[&str])] = &[
    (r"/^a+$/", &[r"/a+$/", r"/^a+/", r"/^a$/"]),
    (r"/[abc]*?/", &[r"/[abc]/", r"/[^abc]*?/"]),
    (r"/[^\d\-a-z]/", &[r"/[\d\-a-z]/", r"/[^\D\-a-z]/"]),
    (r"/\w{2,3}\b/", &[r"/\w\b/", r"/\W{2,3}\b/"]),
    (
        r"/(?=a)(?!b)(?<=c)(?<!d)/",
        &[
            r"/(?!a)(?!b)(?<=c)(?<!d)/",
            r"/(?=a)(?=b)(?<=c)(?<!d)/",
            r"/(?=a)(?!b)(?<!c)(?<!d)/",
            r"/(?=a)(?!b)(?<=c)(?<=d)/",
        ],
    ),
    (r"/(?:x|y)?/", &[r"/(?:x|y)/"]),
    (r"/\p{L}\P{Lu}/u", &[r"/\P{L}\P{Lu}/u", r"/\p{L}\p{Lu}/u"]),
    (r"/(a+)+/", &[r"/(a+)/", r"/(a)+/"]),
    (r"/[]/", &[r"/[^]/"]),
    (r"/[^]/", &[r"/[]/"]),
    (r"/(?<n>a)\k<n>/", &[]),
    (r"/./", &[]),
    (r"/[\p{L}]/u", &[r"/[^\p{L}]/u", r"/[\P{L}]/u"]),
    (r"/\cA[\b]/", &[r"/\cA[^\b]/"]),
    (r"/a|b?/", &[r"/a|b/"]),
    (r"/(?=a)*/", &[r"/(?=a)/", r"/(?!a)*/"]),
];
