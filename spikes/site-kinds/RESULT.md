# Site kinds: result

Every expression mutant fits one ternary, if the site is a value and not a reference. Statement mutants need five more forms.
StrykerJS 10.2.0 changes the meaning of the unmutated program, or stops, in 14 of the 16 cases tried in `stryker-defects.mjs`. Do not copy its placers.
The first design needed three corrections: lemma 1 (text and names), lemma 3 (constant replacements, bigint) and the baseline build. See "Issues".

Run all probes: `cd spikes/site-kinds && npm install && npm run probes`

Last run: PASS, 373 cases in 16 files, Node v26.13.1, oxc-transform 0.164.0, tsc 7.1.2, StrykerJS source at `79fd471e`, StrykerJS package 10.2.0.

`M` is the mutant, `O` is the original, `S.MU` is the switch.

# Part 1. StrykerJS default mutators

Files are in `packages/instrumenter/src/`. `mutators/mutate.ts` lists 18 mutators, and all are on by default (`excludedMutations` defaults to `[]`). The last column is the mutant count on the non-test files of `corpus/es-toolkit/src` (856 files, 12,653 mutants, `corpus-counts.mjs`).

| Name (`mutators/<file>`) | Nodes | Replacements | Exclusions | Corpus |
|---|---|---|---|---|
| ConditionalExpression (`conditional-expression-mutator.ts`) | Test of `for`, `while`, `do` | `false` | | 3660 |
| | Test of `if` | `true`, `false` | A `?:` test is not matched as a test | |
| | Other binary or logical expression with `!= !== && < <= == === > >= \|\|` | `true`, `false` | Direct operand of `\|\|`: only `false`. Direct operand of `&&`: only `true`. `??` is not in the list. | |
| | `for` with no test | Same loop with test `false` | | |
| | `case` or `default` with a body | Same case with an empty body | Empty case | |
| BlockStatement (`block-statement-mutator.ts`) | Each block | `{}` | Empty block. Constructor body that holds `super()` when the class has parameter properties or initialized fields. Class static blocks are another node type, so they have no mutant. | 2750 |
| EqualityOperator (`equality-operator-mutator.ts`) | Binary expression | `<`→`<=`,`>=`; `<=`→`<`,`>`; `>`→`>=`,`<=`; `>=`→`>`,`<`; `==`↔`!=`; `===`↔`!==` | | 1780 |
| StringLiteral (`string-literal-mutator.ts`) | String literal | `""`, or `"Stryker was here!"` if it is empty | Import and export declarations, `import()`, `require()`, `Symbol()`, `import x = require()`, JSX attribute, expression statement, TS literal type, key of an object property, object method or class property | 1452 |
| | Template literal | Empty template, or `` `Stryker was here!` `` if it is empty. All embedded expressions go away. | | |
| BooleanLiteral (`boolean-literal-mutator.ts`) | `true`, `false` | The other one | | 516 |
| | `!x` | `x` | | |
| LogicalOperator (`logical-operator-mutator.ts`) | Logical expression | `&&`→`\|\|`; `\|\|`→`&&`; `??`→`&&` | | 492 |
| UpdateOperator (`update-operator-mutator.ts`) | Update expression | `++`↔`--`, prefix stays | | 327 |
| ArithmeticOperator (`arithmetic-operator-mutator.ts`) | Binary expression | `+`↔`-`; `*`↔`/`; `%`→`*` | Right side is a string or template literal, or left side is. If the left side is a binary expression, its right operand is checked. `**` is not mutated. | 313 |
| ArrayDeclaration (`array-declaration-mutator.ts`) | Array literal | `[]`, or `["Stryker was here"]` if it is empty | | 304 |
| | `Array(…)`, `new Array(…)` | No arguments, or `[]` as the argument if there is none | Callee must be the identifier `Array` | |
| CallExpression (`empty-expression-mutator.ts`) | Expression statement that is a call | `;` | `super()`. Dropped if any other mutant sits in the same subtree. An optional call `a?.()` does not match. | 276 |
| | `throw new X(…)` | `;` | Same subtree rule | |
| | Call in a template expression (Svelte, HTML) | `void 0` | Not used for JS and TS files (`isExpressionContext: false` in `instrumenter.ts`) | |
| MethodExpression (`method-expression-mutator.ts`) | Call or optional call of `a.name()`, name not computed | Call removed: `charAt filter reverse slice sort substr substring trim`. Swapped: `endsWith`↔`startsWith`, `every`↔`some`, `toLocaleLowerCase`↔`toLocaleUpperCase`, `toLowerCase`↔`toUpperCase`, `trimEnd`↔`trimStart`, `min`↔`max`, `setDate`↔`setTime`, `setFullYear`↔`setMonth`, `setHours`↔`setMinutes`, `setSeconds`↔`setMilliseconds`, `setUTCFullYear`↔`setUTCMonth`, `setUTCHours`↔`setUTCMinutes`, `setUTCSeconds`↔`setUTCMilliseconds`. One way: `setUTCDate`→`setTime`. | | 222 |
| ArrowFunction (`arrow-function-mutator.ts`) | Arrow with an expression body | `() => undefined`. Parameters and `async` go away. | Body is `undefined` | 114 |
| BitwiseOperator (`bitwise-operator-mutator.ts`) | Binary expression | `&`↔`\|`; `^`→`&`; `<<`↔`>>`; `>>>`→`>>` | | 104 |
| Regex (`regex-mutator.ts`) | Regex literal, string in `new RegExp("…")` | `weapon-regex` level 1 | Empty pattern, or pattern that `weapon-regex` cannot parse | 102 |
| OptionalChaining (`optional-chaining-mutator.ts`) | `a?.b`, `a?.[b]`, `a?.()` | Same link without `?.` | | 72 |
| UnaryOperator (`unary-operator-mutator.ts`) | `+x`, `-x`, `~x` | `-x`, `+x`, `x` | | 65 |
| ObjectLiteral (`object-literal-mutator.ts`) | Object literal | `{}` | Empty object | 64 |
| AssignmentOperator (`assignment-operator-mutator.ts`) | Compound assignment | `+=`↔`-=`; `*=`↔`/=`; `%=`→`*=`; `<<=`↔`>>=`; `&=`↔`\|=`; `^=`→`&=`; `>>>=`→`>>=`; `&&=`↔`\|\|=`; `??=`→`&&=` | Right side is a string or template literal, except for `&&= \|\|= ??=` | 40 |

**Placement.** `mutant-placers/index.ts` tries three placers in order for each node.

| Placer | Output | Refuses |
|---|---|---|
| `expression-mutant-placer.ts` | `act("0") ? M : (cov("0"), O)` | Key of an object property, inner link of a member/call/`!` chain, child of a tagged template, operand of `delete`, left side of an assignment |
| `statement-mutant-placer.ts` | `if (act("0")) { M } else { cov("0"); O }`. For a block, the if/else goes inside the block. | Nothing |
| `switch-case-mutant-placer.ts` | `case x: if (act("0")) {} else { cov("0"); body }` | Nothing |

- A refused node hands its mutants to the nearest ancestor that a placer accepts (`registerInPlacementMap` in `transformers/babel-transformer.ts`).
- The expression placer keeps function names only for `const f = …`. It uses an IIFE for arrows and adds an id to `function` and `class` expressions. It also adds the id for an object property in a variable declaration, but not for an arrow there.
- **Nested mutants.** Each mutant arm is a plain copy of the placement node with only that mutant applied (`applied` in `mutant.ts`). Only the original arm holds the inner switches. Size grows with nodes × depth.
- **Skipped subtrees** (`shouldSkip` in `babel-transformer.ts`, `isTypeNode` in `util/syntax-helpers.ts`): decorators, `import` declarations, enums, type annotations, `declare` variables and modules, and **the full contents of `x as T`**. `satisfies` and `<T>x` contents are mutated. On the corpus, stripping the types first gives 12,733 mutants instead of 12,653 (`corpus-as-loss.mjs`).
- A switch is a function call with a string compare, and the original arm always calls the coverage function.
- `disable-type-checks.ts` puts `// @ts-nocheck` in files, so StrykerJS does not type check wrapped code.

# Part 2. Probe results

A probe compares four runs: original and mutant as plain text, and the wrapped code with the switch off and on. It compares logged events, result, error name and message, and compile errors. "Meaning changed" lists forms that are proved wrong. Those cases PASS when the probe sees the change.
Rows for the type check report `tsc` codes instead. For three of them the first expected code was wrong, and the expectation is now what `tsc` printed.
Each case with its detail is in `probe-results.tsv`.

| Position | Form | Meaning kept | Meaning changed | Verdict |
|---|---|---|---|---|
| await | ternary | operands of +; number of microtask ticks |  | PASS |
| await | eager helper | operands of + |  | PASS |
| await | () => thunk |  | site moved into a thunk | PASS |
| yield | ternary | operands of +; yield* delegate |  | PASS |
| yield | eager helper | operands of + |  | PASS |
| removed body | early return | generator body; async body gives a promise; async generator body |  | PASS |
| async arrow | ternary | expression body; rejection stays a rejection |  | PASS |
| eager binary operator | ternary | operand order and coercion order; left operand changed by the right operand; left operand throws; coercion of the left operand throws; bigint; string and number; operands with side effects |  | PASS |
| eager binary operator | __bin(7, a, b) | operand order and coercion order; left operand changed by the right operand; left operand throws; coercion of the left operand throws; bigint; string and number; operands with side effects |  | PASS |
| lazy operator | helper |  | a && b by an eager helper | PASS |
| lazy operator | ternary | a && b |  | PASS |
| value-difference record | __rec(7, a, b) | 5 + 0 equals 5 - 0; 5 + 2 differs; NaN on both sides; -0 + 0 is 0, -0 - 0 is -0; object operand counts as differs; bigint operand counts as differs |  | PASS |
| value-difference record | shadow without a primitive check |  | shadow of an object operand runs user code twice | PASS |
| value-difference record | shadow without a bigint check |  | shadow of 1n >> 2n ** 31n throws | PASS |
| lemma 3 on a constant replacement | equal value ⇒ same run | x < 3 → true on a local variable | next() < 3 → true skips the call; o.x < 3 → true skips a getter | PASS |
| class field | ternary | initializer that reads this; static initializer; initializer that reads super |  | PASS |
| static block | ternary | expression |  | PASS |
| static block | braced if | removed body |  | PASS |
| static block | early return |  | removed body | PASS |
| getter and setter | early return | getter body; setter body |  | PASS |
| constructor | ternary | argument of super(); expression before super(); super() inside a logical site |  | PASS |
| constructor | early return | removed derived body; removed base body |  | PASS |
| arrow expression body | ternary | value; object body |  | PASS |
| arrow expression body | ternary, no outer parentheses | object body without parentheses |  | PASS |
| parameter default | ternary | value and f.length; dead zone of a later parameter |  | PASS |
| template literal part | ternary | embedded expression; order of toString calls | quasi text wrapped | PASS |
| spread | ternary | call argument; object spread | spread element itself wrapped | PASS |
| sequence expression | ternary | part of a sequence; replacement is a sequence, arm with parentheses | replacement is a sequence, arm without parentheses | PASS |
| temporal dead zone | ternary | initializer that reads its own name |  | PASS |
| temporal dead zone | helper |  | helper declared with const after its first use | PASS |
| nested mutants | ternary | outer and inner site, outer active; outer and inner site, inner active |  | PASS |
| nested mutants | ternary chain | four mutants on one node |  | PASS |
| JSX attribute | ternary | expression container; spread attribute | string attribute wrapped without a container | PASS |
| JSX attribute | {ternary} | string attribute | string attribute with an entity copied as raw text | PASS |
| JSX attribute | switch in the arrow body | arrow in an attribute |  | PASS |
| JSX child | ternary | expression container; container between text | child wrapped without a container becomes text | PASS |
| directive | ternary |  | 'use strict' wrapped | PASS |
| directive | if before |  | statement inserted before a directive | PASS |
| directive | if/else |  | function body moved into if/else (StrykerJS); 'use server' read by toString | PASS |
| directive | early return after the directives | statement inserted after a directive |  | PASS |
| import and export strings | ternary | dynamic import argument, run time only | module source wrapped; string export name wrapped; import attribute wrapped | PASS |
| object key | ternary | computed key; computed key order against values | string key wrapped; shorthand value wrapped | PASS |
| object key | [ternary] | string key made computed | __proto__ key made computed | PASS |
| class member name | ternary | computed method name | method name 'k'() wrapped | PASS |
| class member name | [ternary] | method name 'k'() made computed | 'constructor'() made computed | PASS |
| literal value | ternary | string; array and object literals are new for each evaluation; regex lastIndex is new for each evaluation | invalid mutant regex kills the module when it is inactive | PASS |
| function and class names | ternary | value inside a named arrow | const declaration; let reassignment; object property; object property outside a declaration; computed object key; symbol object key; parameter default; destructuring default; array destructuring default; logical assignment; class field; private class field; static class field; parenthesised arrow; __proto__ variable; export default arrow; anonymous class | PASS |
| function and class names | keyed ternary {["f"]: fn}["f"] | const declaration; let reassignment; object property; object property outside a declaration; computed object key; parameter default; destructuring default; array destructuring default; logical assignment; class field; private class field; static class field; parenthesised arrow; __proto__ variable; export default arrow; anonymous class; class name read in a static field |  | PASS |
| function and class names | switch in the arrow body | const declaration; let reassignment; object property; object property outside a declaration; computed object key; symbol object key; parameter default; destructuring default; array destructuring default; logical assignment; class field; private class field; static class field; parenthesised arrow; __proto__ variable; export default arrow | StrykerJS arrow replacement drops parameters: f.length; StrykerJS arrow replacement drops async; StrykerJS arrow replacement drops destructuring errors | PASS |
| function and class names | {"__proto__": fn}["__proto__"] |  | plain key __proto__ instead of a computed key | PASS |
| function and class names | function f() {} instead of function() {} |  | StrykerJS named function expression | PASS |
| V8 error message | ternary | for (x of p \|\| q) | a.trim().foo(); (p \|\| q)(); const { x } = o?.p | PASS |
| V8 error message | ternary on the chain root | a.trim().foo(); (p \|\| q)() |  | PASS |
| V8 error message | switch on the method name `o[(…)](x)` |  | o.every(f), method missing | PASS |
| V8 error message | __add(7, a, b) | missing operand of + |  | PASS |
| method name | switch on the method name `o[(…)](x)` | this and order |  | PASS |
| Function.prototype.toString | ternary |  | source text of a function that holds a site | PASS |
| switch set after the module is loaded | ternary |  | arrow at the top level | PASS |
| switch set after the module is loaded | switch in the arrow body | arrow at the top level |  | PASS |
| delete | ternary | whole expression wrapped; object part a.trim().b, no reference lost | operand wrapped | PASS |
| typeof | ternary | comparison typeof x === "undefined" | undeclared operand wrapped | PASS |
| typeof | helper | comparison by eager helper |  | PASS |
| void | ternary | operand wrapped |  | PASS |
| direct eval | ternary | argument wrapped; whole call wrapped, sloppy var leak | callee wrapped | PASS |
| new.target | ternary | operand of a comparison |  | PASS |
| new.target | function thunk |  | comparison moved into function() thunks | PASS |
| import.meta | ternary | operand of + |  | PASS |
| function body | early return | return; hoisted function used before its declaration; two functions with one name; temporal dead zone |  | PASS |
| function body | if/else around the body | hoisted function used before its declaration; var with a parameter name | two functions with one name; var and function with one name | PASS |
| block | braced if: { if (MU!==7) { … } } | const and let shadow outer names; temporal dead zone in the block; function declaration, strict; function declaration, sloppy var hoisting; var stays visible after the block; break and continue to labels; labelled block; return in a removed block; try block; catch block; finally block; else block |  | PASS |
| block | early return |  | early return used for a block that is not a function body | PASS |
| removed statement | if without braces |  | dangling else; dangling else, outer test false | PASS |
| removed statement | { if (MU!==7) … } | dangling else; throw; call that is the body of a label |  | PASS |
| loop without a test | switch in the loop test | for (;;) → for (;false;) |  | PASS |
| loop without a test | if/else |  | labelled loop moved into if/else (StrykerJS) | PASS |
| loop and if test | constant ternary | while, do-while, for |  | PASS |
| switch case | braced if around the case body | case body with break and fall through; let used only in its own case | let shared with a later case (StrykerJS); function shared with a later case; outer name shadowed for the whole switch | PASS |
| switch case | ternary | case test |  | PASS |
| StrykerJS 10.2.0, no mutant active | StrykerJS output | super() in a derived constructor with parameter properties (excluded); a.b() keeps this | arrow name in an object that is not declared by const; arrow name in an object property of a const; arrow name in a class field; arrow name in a parameter default; 'use strict' or 'use server' in a function body; continue to a label of for (;;); let shared by two switch cases; call in an array pattern target; call in an update target; call in a for-of target; super.slice(); string method name 'k'() {}; string export name; two functions with one name in a function body | PASS |
| StrykerJS 10.2.0 mutant set | StrykerJS output | code inside `as` has no mutants; code inside `satisfies` has mutants; code inside `<T>x` has mutants; a function inside `as` has no mutants; enum members have no mutants; decorator arguments have no mutants; a call in an expression has no CallExpression mutant; a call statement has one, if nothing inside it has a mutant |  | PASS |
| assignment target | ternary | member target: only its object part wrapped; update operand: only its object part wrapped; compound target: only its object part wrapped; array pattern target: only its object part wrapped; object pattern target: only its object part wrapped; for-of target: only its object part wrapped; for-in target: only its object part wrapped | member target wrapped; update operand wrapped; compound target wrapped; array pattern target wrapped; object pattern target wrapped; for-of target wrapped; for-in target wrapped | PASS |
| pattern used as a target | ternary | default inside a pattern; computed key inside a pattern | ({ x } = v) pattern wrapped | PASS |
| update expression | ternary on the whole expression | postfix value; prefix value; target evaluated once: a[k()]++; closure capture in a for loop head |  | PASS |
| compound assignment | ternary on the whole expression | a.b += c; logical assignment keeps the short circuit |  | PASS |
| compound assignment | helper | identifier target by helper: x = __add(7, x, v) | member target by helper evaluates its object twice | PASS |
| missing semicolon | text splice |  | site at the start of a statement; nested site at the left edge: a.slice().push(1) | PASS |
| missing semicolon | text splice, guarded: prefix "0," | site at the start of a statement |  | PASS |
| missing semicolon | text splice, guarded | removed statement in braces |  | PASS |
| missing semicolon | text splice: prefix ";" |  | prefix ";" in an if branch | PASS |
| tokens that join | text splice |  | unary - → + before unary +: -+a; binary - → + before unary +: a-+b | PASS |
| tokens that join | text splice, guarded: operands in parentheses | binary - → + before unary +: a-+b |  | PASS |
| operator precedence | operator token replaced in place |  | a \| b ^ c, \| → &; a ^ b \| c, \| → &; a ?? b ?? c, ?? → && | PASS |
| operator precedence | operands in parentheses | a \| b ^ c, \| → &; a ^ b \| c, \| → &; a ?? b ?? c, ?? → && |  | PASS |
| comments | text splice | line comment inside a copied span |  | PASS |
| `this` in a call | ternary | whole call wrapped; call in object position, no ?. to its left; call as a callee f()(); logical callee (a \|\| b)() | member callee wrapped | PASS |
| optional chain | ternary | call left of the first ?.: a.trim()?.length; parentheses end the chain: (a?.b).c; argument inside a chain a?.f(1 + 2); computed key inside a chain a?.[x + y] | inner link of a?.b.c wrapped; a?.b() callee wrapped; call right of a ?.: a?.trim().length | PASS |
| optional chain | ternary on the chain root | inner link of a?.b.c; a?.b(); a.b?.(); call right of a ?.: a?.trim().length |  | PASS |
| super.m() | ternary | whole call wrapped | callee wrapped; method removal gives bare `super` | PASS |
| tagged template | ternary | whole tagged template wrapped; template object identity; expression in a tagged template | tag wrapped; quasi wrapped | PASS |
| enum member | ternary | numeric initializer | string initializer gets a reverse mapping; member after a wrapped member has no value | PASS |
| type-only operators | ternary | value inside as; value inside satisfies; value inside <T>x; value inside x!; literal inside as const | arrow name through as; this through a wrapped callee with !; assignment target with as; a?.b!.c is one chain, link wrapped | PASS |
| type-only operators | switch in the arrow body | arrow name through as |  | PASS |
| type-only operators | ternary on the chain root | a?.b!.c is one chain, root wrapped |  | PASS |
| parameter property | early return | removed base constructor body; removed derived constructor body, define fields; removed derived constructor body, assign fields |  | PASS |
| parameter property | if/else |  | super() moved into if/else, define fields; super() moved into if/else, assign fields | PASS |
| parameter property | ternary | default value |  | PASS |
| decorator | ternary | argument |  | PASS |
| decorator | early return | body of a decorated method |  | PASS |
| no run-time code | no site | declare const; declare module; declare enum; declare class; overload signature; interface and type; abstract method; type argument; type predicate and typeof query; import type |  | PASS |
| no run-time code | ternary | declare class field has no initializer |  | PASS |
| namespace | ternary | exported value |  | PASS |
| namespace | switch in the arrow body | exported arrow name |  | PASS |
| type check of the wrapped code | tsc | as const, switch on the inner literal; type assertion; non-null; contextual type of an arrow parameter; helper on number; numeric enum member; super() after an early return, parameter property; super() inside if/else, parameter property, target esnext; namespace value; overload signatures | as const; satisfies; literal type of a const; union member of a literal; object literal with a needed property; contextual type through the keyed form; narrowing by an if test; narrowing by a helper call; narrowing by a typeof test; minus on strings; removed body with a return type; removed body, if around; definite assignment after a removed block; string enum member; enum member after a computed member; const enum member; empty derived constructor (the text mutant); strict property initialization; decorator argument; computed key from a string key; declare const initializer | PASS |

# Part 3. Eager binary operators

| Question | Ternary `(S.MU === 7 ? a - b : a + b)` | Helper `__bin(7, a, b)` |
|---|---|---|
| Evaluation order | Same as plain | Same as plain. Operands are read left to right, then coerced left to right. |
| `await`, `yield`, `this`, `typeof undeclared` in an operand | Correct | Correct |
| `&&`, `\|\|`, `??` | Correct | Wrong, the right operand is evaluated always |
| Size, left-deep chain of `n` operators | Quadratic | Linear |
| Shared type feedback | None, each site has its own | All sites share it. This is the cost below. |
| Value-difference record | Not possible without temporaries, because a second operator needs the operand values | Natural: compute both results from `a` and `b` |
| Type check of the wrapped file | Narrowing is lost | Narrowing is lost |

Code size in characters (`node binary-forms-size.mjs`), operands of the form `v0.x`:

| Operators in the chain | Plain | Ternary | Helper |
|---|---|---|---|
| 1 | 9 | 28 | 18 |
| 4 | 24 | 130 | 60 |
| 16 | 91 | 1,030 | 242 |
| 64 | 379 | 13,270 | 1,010 |
| `a.length<b.length`, 4 mutants | 17 | 96 | 25 |

Cost with no active mutant (`node binary-forms-bench.mjs`). Median ns per iteration, range in brackets, 7 processes per form in alternation, 60 million iterations, calls of 10,000, switch changed 3 times before the timed part. Results of all forms are equal. Apple M4 Pro, load average 8 to 11 from other work on 12 cores.

| Form | Integer loop, 7 sites | Float loop, 8 sites |
|---|---|---|
| Plain | 1.61 (1.53–1.89) | 1.57 (1.56–1.71) |
| Ternary, module `let` | 1.81 (1.74–2.16) | 1.57 (1.53–1.97) |
| Ternary, field of a `const` object | 1.62 (1.55–2.05) | 1.56 (1.50–1.67) |
| Ternary, `globalThis` property | 1.67 (1.53–1.91) | 1.58 (1.51–1.88) |
| Helper, used by this loop only | 1.92 (1.68–2.04) | 1.65 (1.61–1.76) |
| **Helper, other sites pass strings and bigints** | **6.53** (6.41–10.42) | **2.80** (2.69–3.79) |
| Record helper, used by this loop only | 1.68 (1.55–2.24) | 1.58 (1.56–1.64) |
| Record helper, other sites pass strings and bigints | 6.72 (6.52–9.64) | 3.02 (2.90–4.18) |
| StrykerJS switch with coverage | 50.7 (47.7–93.5) | 57.3 (55.4–61.6) |

- The ternary has no measurable cost in these loops. No profile was made, but both loops carry a dependency from one iteration to the next, which can hide a predicted compare. A loop with independent iterations can show more.
- The helper costs 1.8× to 4.1× in a real program, because one string `+` anywhere spoils the feedback for all number sites.
- An earlier version of the benchmark, with less warm-up, gave 5.5× for the module `let` in the float loop. A field of a `const` object did not show this, so use the field.
- One long call instead of short calls gives the same ranking.
- These are micro results. The end-to-end cost on the test suite belongs to the `harness` spike.

**Choice: emit two builds from one site table.** The baseline build uses record helpers. The mutant build uses ternaries. Both must pass the `fold` test.

Rules for the record:
- Use `Object.is`, not `===`. `NaN` and `-0` need it.
- An operand that is an object, a function, a symbol or a **bigint** counts as "differs". A bigint shadow can throw where the original does not: `1n >> 2n**31n` is `0n`, but `1n << 2n**31n` is a RangeError.
- `===`↔`!==`, `==`↔`!=` and `!x`→`x` always differ, so they need no record.
- Constant replacements (`next() < 3` → `true`) also remove the evaluation of the operands. An equal value does not give the same run. Use lemma 3 there only if each operand is a literal or an initialized local variable, and holds a primitive.
- `x += v` on a plain variable can use `x = __add(7, x, v)`. On `g().b += v` this evaluates `g()` twice, so count it as "differs".

# Part 4. Site kinds for tsmutant

| Site kind | AST nodes (oxc) | Switch form | Skipped when | StrykerJS mutators |
|---|---|---|---|---|
| `Value` | Binary, logical, unary, update and assignment expressions; string, boolean, regex, template, array and object literals; `Array(…)`, `new Array(…)`; tests of `if`, `while`, `do`, `for`; tagged template as a whole | `(S.MU===7 ? M : O)`, one more `S.MU===8 ? …` per mutant | The node is a non-computed key, a directive, an import or export string, the argument of `import()` or `require()`, an enum initializer, in a decorator, or in a type | Arithmetic, Bitwise, Equality, Logical, Conditional (tests and boolean expressions), Boolean, String, Array, Object, Regex, Unary, Update, Assignment |
| `ChainRoot` | A call, optional link or logical expression in callee or object position | The same ternary, on the outermost member or call of the chain. Climb through `!`, `as` and parentheses. Under `delete`, use the full `delete` expression. | Stop below a member that is an assignment, update, pattern or `for` target, and wrap only its object part. Skip a method removal on `super`. | Method, OptionalChaining, and any `Value` mutant in that position |
| `ArrowBody` | Arrow function with an expression body | `(a) => (S.MU===7 ? undefined : body)` | Body is `undefined` | Arrow, with a changed replacement (see Issue 5) |
| `FunctionBody` | Body of a function, method, accessor, constructor or block-bodied arrow | `{ directives; if (S.MU===7) return; body }` | Empty body. Derived constructor body: the mutant is always a type error (TS2377). | Block |
| `Block` | All other blocks: `if`, `else`, loops, `try`, `catch`, `finally`, bare | `{ if (S.MU!==7) { body } }` | Empty block | Block |
| `Statement` | Call statement, `throw new X` | `{ if (S.MU!==7) statement }`. The outer braces are needed. | `super()` | Call |
| `CaseBody` | `case` or `default` with statements | `case x: if (S.MU!==7) { body }` | The body declares a `let`, `const`, `class` or `function` whose name occurs in another case or in a case test. 0 of 107 cases on the corpus. | Conditional |
| `AbsentLoopTest` | `for (;;)` | `for (; S.MU!==7;)` | | Conditional |

Positions that never hold a switch: directive, module specifier, non-computed key, reference (callee, `delete` or `typeof` operand, target), type, enum, decorator, `declare`, overload, template text between the `${}` parts, `...x` itself (its argument is fine), JSX tag, JSX text, JSX string attribute without a container.

Rules that apply to all kinds:
1. A mutant arm is plain text with no inner switch. Put parentheses around each arm that is a sequence or an assignment.
2. Build `M` from the AST, not by replacing the operator token. Token replacement gives another tree for `a | b ^ c`, does not parse for `a ?? b ?? c`, and joins tokens in `-+a` → `++a`.
3. With text splice, a `(` at the start of a statement joins the line before it if that line has no semicolon. Emit `0,(…)` there. AST code generation does not have this problem.
4. Instrument before the TypeScript transform. The transform adds `this.x = x` to a constructor, and a text mutant must not remove that.
5. Read the switch from a field of a `const` object.
6. If a function or class expression is itself the site, use `{["f"]: fn}["f"]` to keep the name. The key must be computed, because of `__proto__`. No default mutator needs this if `ArrowBody` is used.
7. Validate each mutant regex. One invalid pattern stops the module from loading for all mutants.

# Issues

**In the design**
1. Lemma 3 is wrong for constant replacements. `next() < 3` → `true` has equal values, but the call goes away (`binary-forms.mjs`). ConditionalExpression is the largest mutator, with 3,660 of 12,653 mutants.
2. Lemma 3 needs a bigint rule, see part 3.
3. Lemma 1 cannot hold for text that the program can read. `Function.prototype.toString` shows the switch. V8 error messages for a wrapped callee change from `(p || q) is not a function` to `(intermediate value)… is not a function`. `ChainRoot` keeps the message for callees and objects. A destructuring source (`const { x } = o?.p`) still changes. Detection: compare the baseline run with stock vitest.
4. `fold` needs rules for `ArrowBody`, `FunctionBody`, `AbsentLoopTest`, the extra braces and the `0,` prefix. The forms are not ternaries.
5. StrykerJS replaces `(a, b) => x` with `() => undefined`. This also changes `f.length`, removes `async`, and skips destructuring errors. The proposal is `(a, b) => undefined`, which keeps the name without a wrapper and lets the switch work after load. 110 of 127 such arrows on the corpus have parameters, so some verdicts can differ from StrykerJS. The exact StrykerJS mutant is possible with rule 6.
6. Type check `P[m]` as text, never the wrapped file. The wrapper itself gives errors in correct code: lost narrowing (TS18047), lost literal types (TS2322), `as const` (TS1355), removed bodies (TS2322, TS2454).
7. StrykerJS skips all code inside `x as T`. If tsmutant mutates it, the mutant sets differ (80 more on the corpus).

**In the tools**
8. `super()` inside if/else, in a class with parameter properties: oxc-transform and `tsc --target esnext` both emit `this.x = x` before `super()`. The class then always throws. `tsc` gives no error at that target, and gives TS2401 at `es2020`. The early return has no such problem.
9. oxc-transform rejects `export let` in a namespace, and its default legacy-decorator output calls `require` in an ES module.

**In StrykerJS 10.2.0, with no mutant active** (`stryker-defects.mjs`)
10. Function names are lost for arrows in object properties, class fields and parameter defaults.
11. Directives in function bodies are dropped (`'use strict'`, `'use server'`). The corpus has 1 such function.
12. `continue label` does not compile when the label is on a `for (;;)`.
13. A `let` shared by two `switch` cases is no longer shared.
14. A function body with two functions of one name does not load as a module.
15. `[a.slice().b] = c` gives invalid code. `a.slice().b++`, `for (a.slice().b of c)`, `super.slice()`, `class { 'k'() {} }` and `export { a as 'b-c' }` stop the instrumenter.

# Not tested

- The forms are hand-written in the probes. This spike did not run them over the corpus. The `fold` test does that.
- Vite's module-runner transform, `import.meta.glob` and other calls that Vite reads as static text.
- Decorators of the 2023 standard. Only legacy decorators ran.
