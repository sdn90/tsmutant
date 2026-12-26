use crate::mutants::tests::node::Mode::{self, Module, Sloppy, Strict};

pub const CASES: &[(&str, Mode, &str)] = &[
    (
        "value: operand order and coercion",
        Strict,
        "const n = (v) => ({ valueOf: () => (log('of' + v), v) }); log(n(5) + n(2), n(5) - n(2), n(9) % n(4), 6 / 3, 6 * 3)",
    ),
    (
        "value: comparisons",
        Strict,
        "for (const [a, b] of [[1, 2], [2, 2], [3, 2]]) log(a < b, a <= b, a > b, a >= b, a == b, a != b, a === b, a !== b)",
    ),
    (
        "value: bitwise",
        Strict,
        "for (const [a, b] of [[12, 10], [-9, 2]]) log(a & b, a | b, a ^ b, a << b, a >> b, a >>> b, ~a)",
    ),
    (
        "value: logical operators are lazy",
        Strict,
        "for (const v of [0, 1, null]) log(log(v) && log('and'), log(v) || log('or'), log(v) ?? log('nullish'))",
    ),
    ("value: nested sites", Strict, "log(1 + 2 + 4 * 3 - 5)"),
    (
        "value: literals",
        Strict,
        "log('text', '', `t${1 + 2}x`, ``, true, false, [1], [], { a: 1 }, new Array(3), Array(2), Array())",
    ),
    (
        "value: literals are new for each evaluation",
        Strict,
        "const f = () => [1]; const g = () => /a/g; const r = g(); r.test('aa'); log(f() === f(), r.lastIndex, g().lastIndex)",
    ),
    (
        "value: regular expressions",
        Strict,
        r"for (const t of ['ab1', 'b', '12', 'é ']) log(/^a[bc]+\d$/.test(t), /[^\s]/u.test(t), /(?=b)\w?/.exec(t), new RegExp('^\\w+$', 'u').test(t), /^/.test(t))",
    ),
    (
        "value: unary",
        Strict,
        "const a = 3, t = true; log(-a, +a, ~a, !t, !!t, - -a, -(+a))",
    ),
    (
        "value: update",
        Strict,
        "let i = 5; const a = [1, 1]; const k = () => (log('k'), 0); log(i++, ++i, i--, --i, i); a[k()]++; log(a)",
    ),
    (
        "value: compound assignment",
        Strict,
        "let a = 5; const o = { b: 6 }; const g = () => (log('g'), o); log(a += 2, a -= 3, a *= 2, a /= 4, a %= 2, a <<= 2, a |= 3, a &= 6, a ^= 5, a >>= 1, a >>>= 1); g().b += 2; log(o)",
    ),
    (
        "value: logical assignment is lazy",
        Strict,
        "let a = 1, b = 0, c = null; a ||= log('or'); b &&= log('and'); c ??= log('nullish'); log(a, b, c)",
    ),
    (
        "value: assignment keeps function names",
        Strict,
        "let f; f ??= (a) => a; let g = 0; g ||= function () { return 1 }; log(f.name, g.name)",
    ),
    (
        "value: closure capture in a loop head",
        Strict,
        "const f = []; for (let i = 0; i < 3 && i > -3; i++) f.push(() => i); log(f.map((g) => g()))",
    ),
    (
        "value: tests of statements",
        Strict,
        "let n = 0; while (n < 3) n++; do { n++ } while (n < 6); for (; n < 9;) n++; if (n === 9) log('nine'); else log('other'); if (log(n)) log('truthy')",
    ),
    (
        "value: test identifiers",
        Strict,
        "for (const v of [0, 1, {}, 'a']) { if (v) log('yes'); else log('no') }",
    ),
    (
        "value: call in a test",
        Strict,
        "const next = () => log(1); if (next() < 3) log('small'); if (next() === 1) log('one')",
    ),
    (
        "value: await and yield operands",
        Strict,
        "const f = async () => (await log(1)) + (await log(2)); log(await f()); function* g() { log((yield 1) + (yield 2)); yield* [5] } const i = g(); log(i.next(), i.next(3), i.next(4), i.next())",
    ),
    (
        "value: microtask order",
        Strict,
        "const p = Promise.resolve().then(() => log('a')).then(() => log('b')).then(() => log('c')); const f = async () => { log((await 1) + 1) }; await Promise.all([f(), p])",
    ),
    (
        "value: parameter defaults",
        Strict,
        "function f(a, b = a + 1, c = b + 1) { log(f.length, b, c) } f(2); function g(a = b + 1, b = 1) { log(a) } try { g() } catch (e) { log(e.name) } g(1, 1)",
    ),
    (
        "value: patterns",
        Strict,
        "const { v = 1 + 2, ['a' + 1]: w = 'd' } = { a1: 7 }; let z; [z = 4 * 2] = []; ({ z = 1, ...z } = { q: 1 }); log(v, w, z)",
    ),
    (
        "value: spread and sequence",
        Strict,
        "log(Math.max(...[1, 2]), { ...{ a: 1 }, b: 2 }, (log('s'), 1 + 2), !(log('a'), 1))",
    ),
    (
        "value: temporal dead zone",
        Strict,
        "try { let q = q + 1 } catch (e) { log(e.name) } const f = () => (late < 3 ? 'low' : 'high'); try { log(f()) } catch (e) { log(e.name) } let late = 1; log(f())",
    ),
    (
        "value: comparison in the dead zone",
        Strict,
        "function f() { if (late < 3) return 'low'; return 'high' } try { log(f()) } catch (e) { log(e.name) } let late = 1; log(f())",
    ),
    (
        "value: typeof undeclared",
        Strict,
        "log(typeof undeclared === 'undefined', typeof undeclared)",
    ),
    (
        "value: typeof of a name that the mutant leaves alone",
        Strict,
        "const t = 'a', n = 1; const f = [() => typeof absent.trim(), () => typeof (absent.slice() as any)!, () => typeof absent?.trim(), () => typeof !absent, () => typeof ~absent, () => typeof absent.trim().length]; for (const g of f) try { log(g()) } catch (e) { log(e.name) } log(typeof t.trim(), typeof !n, typeof (n + 1)); if (typeof t.trim()) log('test')",
    ),
    (
        "value: void, in, instanceof",
        Strict,
        "log(void log(1 + 2), 'a' in { a: 1 }, [] instanceof Array)",
    ),
    (
        "value: new.target",
        Strict,
        "function F() { log(new.target === undefined) } F(); new F()",
    ),
    (
        "value: tagged template",
        Strict,
        "const o = { p: 1, tag(s, ...v) { return [this?.p, s.raw.join('|'), ...v] } }; log(o.tag`a${1 + 2}b`); const t = (s) => s; const f = () => t`x`; log(f() === f(), f().length)",
    ),
    (
        "value: object keys",
        Strict,
        "log({ 'a': 'v', ['b' + 1]: 'w', 3: 4, c() { return 1 } }, Object.keys({ '__proto__': null }).length)",
    ),
    (
        "value: class fields",
        Strict,
        "class P { get p() { return 2 } } class A extends P { n = 3; x = this.n + 2; static s = 1 + 1; #h = 4 * 2; z = super.p + 1; h() { return this.#h } ['k' + 1]() {} 'q'() {} } log(new A(), A.s, new A().h(), Object.getOwnPropertyNames(A.prototype))",
    ),
    (
        "value: static block",
        Strict,
        "class A { static { this.a = 1 + 2; if (this.a > 1) { this.b = 1 } } } log(A.a, A.b)",
    ),
    (
        "value: constructor before super",
        Strict,
        "class P { constructor(v) { this.v = v } } class A extends P { constructor(b) { b && super(1 + 2); } } log(new A(true)); try { new A(false) } catch (e) { log(e.name) }",
    ),
    (
        "value: heritage",
        Strict,
        "class B { m() { return 1 } } const none = null; class A extends (none || B) {} log(new A().m())",
    ),
    (
        "value: direct eval",
        Strict,
        "const v = 'outer'; { const v = 'inner'; log(eval('v')) }",
    ),
    (
        "value: arrow and anonymous function operands keep names",
        Strict,
        "const f = !(() => 1); const g = 0 || (() => 2); log(f, g.name)",
    ),
    (
        "value: inside type operators",
        Strict,
        "log((1 + 2) as number, (3 - 1) satisfies number, <number>(4 * 2), (5 % 3)!, [1] as const, ('a' as string).length)",
    ),
    (
        "value: arrow name through a cast",
        Strict,
        "const f = ((a) => a) as any; log(f.name, f(1))",
    ),
    (
        "value: dynamic import",
        Strict,
        "const m = 'data:text/javascript,export const a = 1'; log((await import('data:text/javascript,export const a = 1')).a, (await import(m)).a)",
    ),
    (
        "value: parameter property",
        Strict,
        "class A { constructor(public p = 1 + 2) { this.p += 2 } } log(new A())",
    ),
    (
        "value: enum members and namespace values",
        Strict,
        "enum E { A = 1 + 2, B, C = 'c' } namespace N { export const v = 1 + 2; export const f = (a: any) => a } log(E, N.v, N.f.name)",
    ),
    (
        "value: for-of source",
        Strict,
        "try { for (const v of [1, 2].slice(1) || []) log(v) } catch (e) { log(e.name) }",
    ),
    (
        "chain: method calls",
        Strict,
        "const s = ' aBc '; log(s.trim(), s.trim().length, s.slice(1).trimEnd().toUpperCase(), s.startsWith(' '), s.charAt(2).toLowerCase(), [3, 1, 2].sort().reverse()[0], [1, 2].filter((v) => v > 1).length, [1, 0].some((v) => v), Math.min(1, 2)); try { log(Math['max'](1, 2)) } catch (e) { log(e.name) }",
    ),
    (
        "chain: date setters",
        Strict,
        "const d = new Date(0); d.setUTCHours(5); d.setUTCDate(3); log(d.toISOString())",
    ),
    (
        "chain: this is kept",
        Strict,
        "const o = { n: 1, trim() { return function () { return [this?.n, 'plain'] } }, slice() { return this.n } }; log(o.trim()(), o.slice()); const z = 0, h = function () { return this }; try { log((z || h)()) } catch (e) { log(e.message) }",
    ),
    (
        "chain: optional links",
        Strict,
        "for (const a of [null, { b: { c: 1, d() { return this.c } } }]) { for (const f of [() => a?.b.c, () => a?.b?.c, () => a?.b.d?.(), () => (a?.b).c, () => a?.b!.c]) try { log(f()) } catch (e) { log(e.message) } }",
    ),
    (
        "chain: computed link",
        Strict,
        "for (const a of [null, { b: { d() { return 1 } } }]) try { log(a?.['b'].d()) } catch (e) { log(e.name) }",
    ),
    (
        "chain: calls around an optional link",
        Strict,
        "for (const a of [null, ' x ']) for (const f of [() => a?.trim().length, () => (a || 'or')?.trim(), () => a?.at(1 + 1), () => [a]?.slice(0).length, () => (a?.trim)()]) try { log(f()) } catch (e) { log(e.message) }",
    ),
    (
        "chain: optional method keeps this",
        Strict,
        "const o = { n: 1, b() { return this?.n } }; log(o?.b(), o.b?.(), (o?.b)(), (o.b as any)(), o!.b!())",
    ),
    (
        "chain: private member",
        Strict,
        "class A { #v = 1; static r(a) { return a?.#v } } log(A.r(new A())); try { log(A.r(null)) } catch (e) { log(e.name) }",
    ),
    (
        "chain: super method",
        Strict,
        "class B extends Array { slice() { return 'own' } t() { return super.slice().length } u() { return super.some((v) => v) } } const b = new B(); b.push(1, 0); log(b.t(), b.u())",
    ),
    (
        "chain: delete",
        Strict,
        "const a = { b: 1, c: { d: 1 }, slice() { return this.c } }; log(delete a.slice().d, delete a?.b, a.c, a.b); const o = null; try { log(delete o?.b.c) } catch (e) { log(e.name) }",
    ),
    (
        "chain: assignment targets",
        Strict,
        "const a = { s: 1, slice() { return this.t }, t: { b: 1 }, b: 5 } as any; a.slice().b = 9; a.slice().b++; a.slice().b += 9; [a.slice().b] = [log(a.t.b)]; ({ q: a.slice().b } = { q: 8 }); for (a.slice().b of [7]); for (a.slice().b in { k: 1 }); (a.slice().b as any) = 3; (a.slice()!.b)! += 1; (<any>a.slice().b)++; log(a.b, a.t.b)",
    ),
    (
        "chain: deep target object",
        Strict,
        "const a = { slice() { return this.t }, t: { u: { b: 1 } }, u: { b: 5 } }; a.slice().u.b = 9; log(a.t.u.b, a.u.b)",
    ),
    (
        "chain: error text",
        Strict,
        "const a = ' x ', p = 0, q = 1; for (const f of [() => a.trim().foo(), () => (p || q)(), () => new (p || q)(), () => a.trim().foo.bar]) try { f() } catch (e) { log(e.message) }",
    ),
    (
        "chain: constructor callee",
        Strict,
        "const k = { slice() { return class { v = 1 } }, }; log(new (k.slice())().v)",
    ),
    (
        "chain: tag",
        Strict,
        "const o = { slice() { return (s) => s[0] } }; log(o.slice()`a`)",
    ),
    (
        "arrow body: value",
        Strict,
        "const f = (a, b) => a + b; const g = async () => 1; const h = ({ a }) => a; log(f.length, f.name, f(1, 2), g() instanceof Promise, await g()); try { h() } catch (e) { log(e.name) } log((() => ({ a: 1 }))(), (() => undefined)(), (() => () => 1)().name)",
    ),
    (
        "arrow body: names of holders",
        Strict,
        "const o = { f: (a) => a, ['g']: (a) => a }; class A { static h = (a) => a } const { i = (a) => a } = {}; log(o.f.name, o.g.name, A.h.name, i.name, o.f(1), o.g(1), A.h(1), i(1))",
    ),
    (
        "arrow body: rejection",
        Strict,
        "const f = async () => { throw 1 }; const g = async () => await f(); await g().catch((e) => log('caught', e))",
    ),
    (
        "function body: values and hoisting",
        Strict,
        "function f(p) { return g() + p; function g() { return 1 } function g() { return 2 } } log(f(1)); function v() { var p; p = 1; return p } log(v())",
    ),
    (
        "function body: generators and async",
        Strict,
        "function* g() { yield 1 } async function a() { return 1 } async function* b() { yield 1 } log([...g()], await a(), a() instanceof Promise); for await (const v of b()) log(v)",
    ),
    (
        "function body: accessors and methods",
        Strict,
        "class A { #v = 1; get v() { return this.#v } set v(n) { this.#v = n } m() { return 2 } static s() { return 3 } } const a = new A(); a.v = 5; log(a.v, a.m(), A.s())",
    ),
    (
        "function body: base constructor",
        Strict,
        "class A { y = 1; constructor(public q: number) { this.q += 2 } } log(new A(1))",
    ),
    (
        "function body: derived constructor",
        Strict,
        "class P {} class A extends P { y = 1; constructor(public q: number) { super(); this.q += 2 } } log(new A(1))",
    ),
    (
        "function body: directives stay",
        Sloppy,
        "log((function () { 'use strict'; log(this === undefined); return 1 })())",
    ),
    (
        "function body: dead zone",
        Strict,
        "function f() { return late; let late = 1 } try { log(f()) } catch (e) { log(e.name) }",
    ),
    (
        "block: scopes",
        Strict,
        "const v = [1]; let n = 0; { const v = 5; let q = v; n = q } log(n, v); try { { n = w; const w = 5 } } catch (e) { log(e.name) } a: { n = 1; break a } log(n)",
    ),
    (
        "block: control flow",
        Strict,
        "let n = 0; outer: for (const a of [1, 2, 3]) { for (const b of [1, 2, 3]) { if (b === 2) continue outer; if (a === 3) break outer; n += b } } log(n); log((() => { if (n) { return 1 } return 2 })())",
    ),
    (
        "block: try parts",
        Strict,
        "let n = 0; try { throw 1 } catch (e) { n = e } finally { n += 2 } log(n); if (!n) { n = 5 } else { n = 7 } log(n)",
    ),
    (
        "block: var is not removed",
        Strict,
        "if (log(1)) { var w = 7 } log(typeof w, w); { for (var k of [3]); } log(k)",
    ),
    (
        "block: hoisted function is not removed",
        Sloppy,
        "log(typeof g); { log(g()); function g() { return 4 } } log(typeof g)",
    ),
    (
        "block: lexical declarations",
        Strict,
        "{ class K { v = 1 } using d = { [Symbol.dispose]() { log('disposed') } }; log(new K().v) } log('after')",
    ),
    (
        "statement: dangling else",
        Strict,
        "const a = (v) => { log(v) }, p = 1, q = 2; if (log(1)) a(p); else a(q); if (log(0)) a(p); else a(q)",
    ),
    (
        "statement: throw",
        Strict,
        "const text = 't'; class X extends Error {} try { if (log(1)) throw new X(text); log('after') } catch (e) { log(e.message) }",
    ),
    (
        "statement: label body",
        Strict,
        "const a = () => { log(1) }; b: a(); log(2)",
    ),
    (
        "case body: break and fall through",
        Strict,
        "for (const v of [1, 2, 3, 4]) switch (v) { case 1: log(1); break; case 2: log(2); case 1 + 2: { log(3); break } default: log('d') }",
    ),
    (
        "case body: own declarations",
        Strict,
        "for (const v of [1, 2]) switch (v) { case 1: let q = 2; log(q); break; default: log('d') }",
    ),
    (
        "case body: shared declarations",
        Strict,
        "for (const v of [1, 2]) try { switch (v) { case 1: let q = 2; log(q); case 2: q = 3; log(q); break } } catch (e) { log(e.name) }",
    ),
    (
        "case body: shadowed outer name",
        Strict,
        "const q = 'outer'; for (const v of [1, 2]) try { switch (v) { case 1: let q = 2; break; case 2: log(q) } } catch (e) { log(e.name) }",
    ),
    (
        "case body: var and function",
        Strict,
        "for (const v of [1, 2]) switch (v) { case 1: var w = 2; break; case 2: function g() { return 1 } log(g(), w) }",
    ),
    (
        "absent loop test",
        Strict,
        "let n = 0; outer: for (;;) { for (let i = 0; ; i++) { if (++n > 3) break outer; if (i > 1) continue outer } } log(n)",
    ),
    (
        "static text",
        Strict,
        "const require = (v) => v; log(require('a'), Symbol('b').description); 'loose text'; log(1)",
    ),
    (
        "module strings",
        Module,
        "import { a as q } from 'data:text/javascript,export const a = 1'; export { q as 'x-y' }; export * from 'data:text/javascript,export const c = 2'; export default (v) => v + 1; log(q + 1)",
    ),
    (
        "module default value",
        Module,
        "const a = 1; export default a < 2; export const f = () => a",
    ),
];
