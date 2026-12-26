use crate::mutants::tests::node::Mode::{self, Sloppy, Strict};

pub const EACH_ITERATION_LOGS_ONCE: &[(&str, Mode, &str)] = &[
    (
        "for: a block that captures its binding",
        Strict,
        "const f = []; for (let i = 0; i < 3; i++) { log(i); f.push(() => i) } input.push(f.map((g) => g()))",
    ),
    (
        "for: a header that captures its binding",
        Strict,
        "const f = []; for (let i = 0; i < 3; f.push(() => i), i++) log(i); input.push(f.map((g) => g()))",
    ),
    (
        "for: a body that changes its captured binding",
        Strict,
        "const f = []; for (let i = 0; i < 6; i++) { log(i); f.push(() => i); i++ } input.push(f.map((g) => g()))",
    ),
    (
        "for: no header",
        Strict,
        "let n = 0; for (;;) { log(n); if (++n > 3) break }",
    ),
    (
        "for: continue",
        Strict,
        "for (let i = 0; i < 5; i++) { log(i); if (i % 2) continue; input.push(i) }",
    ),
    (
        "for: empty statement",
        Strict,
        "for (let i = 0; i < 3; log(i), i++);",
    ),
    (
        "for: empty block",
        Strict,
        "for (let i = 0; i < 3; log(i), i++) {}",
    ),
    (
        "for: no iteration",
        Strict,
        "for (let i = 0; i < 0; i++) log(i); while (input.length) log(1); for (const v of input) log(v)",
    ),
    (
        "for-in: statement",
        Strict,
        "for (const k in { a: 1, b: 2 }) log(k)",
    ),
    (
        "for-in: block",
        Strict,
        "for (const k in { a: 1, b: 2, c: 3 }) { log(k); if (k === 'b') break; input.push(k) }",
    ),
    (
        "for-of: break closes the iterator",
        Strict,
        "function* g() { try { for (let i = 0; i < 9; i++) { log(i); yield i } } finally { input.push('closed') } } for (const v of g()) { log(v); if (v === 2) break }",
    ),
    (
        "for-of: a captured pattern",
        Strict,
        "const f = []; for (const [a, b = 7] of [[1, 2], [3]]) { log(a); f.push(() => a + b) } input.push(f.map((g) => g()))",
    ),
    (
        "while: statement",
        Strict,
        "let n = 0; while (n < 3) log(n++)",
    ),
    (
        "while: a var declaration as body",
        Sloppy,
        "var n = 0; while (n < 3) var last = log(n++); input.push(last)",
    ),
    (
        "while: continue in finally",
        Strict,
        "let n = 0; while (n < 3) { try { log(n++) } finally { continue } }",
    ),
    (
        "do-while: statement",
        Strict,
        "let n = 0; do log(n); while (++n < 3)",
    ),
    (
        "do-while: continue goes to the test",
        Strict,
        "let n = 0; do { log(n); if (n === 1) continue; input.push(n) } while (++n < 4)",
    ),
    (
        "label: continue and break of two loops",
        Strict,
        "outer: for (const a of [1, 2, 3]) { log(a); inner: for (const b of [1, 2, 3]) { log(b); if (b === 2) continue outer; if (a === 3) break outer; if (a === 2) break inner } }",
    ),
    (
        "label: a labeled loop as body",
        Strict,
        "outer: for (const a of [1, 2, 3]) inner: for (const b of (log(a), [1, 2, 3])) { log(b); if (b === a) continue outer; if (a === 3) break inner }",
    ),
    (
        "if as body keeps its else",
        Strict,
        "for (const v of [1, 2, 3]) if (log(v) === 2) input.push('two'); else input.push('other')",
    ),
    (
        "loop before an outer else",
        Strict,
        "let n = 0; if (n === 0) { while (n < 3) if (log(n++) === 1) input.push('one') } else input.push('never')",
    ),
    (
        "switch as body",
        Strict,
        "for (const v of [1, 2, 3]) switch (log(v)) { case 1: continue; case 2: break; default: input.push(v) }",
    ),
    (
        "generator",
        Strict,
        "function* g(n) { while (n > 0) { log(n); input.push(yield n); n-- } } const it = g(3); it.next('a'); it.next('b'); it.next('c')",
    ),
    (
        "async function",
        Strict,
        "const f = async (n) => { for (let i = 0; i < n; i++) { log(i); await null } return n }; input.push(await Promise.all([f(2), f(3)]))",
    ),
    (
        "for await: async generator",
        Strict,
        "async function* g() { for (let i = 0; i < 3; i++) { log(i); await null; yield i } } for await (const v of g()) { log(v); if (v === 1) break }",
    ),
    (
        "for await: statement",
        Strict,
        "for await (const v of [Promise.resolve(1), 2]) log(v)",
    ),
    (
        "class members",
        Strict,
        "class C { static total = 0; static { for (const v of [1, 2]) { log(v); C.total += v } } run() { for (const v of [1]) log(v) } } new C().run(); input.push(C.total)",
    ),
    (
        "namespace",
        Strict,
        "namespace N { export const all = []; for (const v of [1, 2]) { log(v); all.push(v) } } input.push(N.all)",
    ),
    (
        "loop inside the site of a chain mutant",
        Strict,
        "input.push([1, 2, 3].filter((n) => { let i = 0; while (i < n) { log(i); i++ } return n > 1 }).slice(1))",
    ),
];
