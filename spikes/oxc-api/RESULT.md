# oxc-api spike: result

**Use AST rewrite, not text splice.** Both give the same program on all 1571 corpus files. The rewrite is 26% faster over the full pipeline, needs no second parse and no source-map repair, and cannot create precedence or ASI bugs. Keep the edit `(span, replacement text)` in each mutant record. The report needs it, and it gives an independent text oracle for the `fold` test.

The full pipeline on 1571 files takes 53 ms on one thread and about 12 ms on 12 threads. oxc is not the bottleneck.

## Pinned versions

| Crate | Version | Features |
|---|---|---|
| `oxc` | 0.164.0 | `full` |
| `oxc_allocator`, `oxc_traverse` | 0.164.0 | not imported in the end; `oxc::allocator` is enough |
| `oxc_resolver` | 11.25.1 | default. `yarn_pnp` is an opt-in feature. |
| `oxc_sourcemap` | 11.0.0 | needed only for `SourceMap` types and `compose` |
| `rayon` | 1.12 | |
| rustc | 1.99.1 | oxc 0.164 needs 1.98 |

Pin with `=`. The API is not stable between minor versions.

## Run it

```
cargo build --release
B=target/release/oxc-api
$B errors                                  # step 1
$B sites                                   # step 2
$B show fixtures/src/entry.ts [splice|rewrite]   # steps 3 to 6
$B verify                                  # fold, AST, code and map comparison on the corpus
$B resolve <dir>                           # step 7
$B semantic                                # step 8
$B bench 15                                # step 9
$B emit <dir> out.jsonl && node smoke.mjs out.jsonl <es-toolkit copy with node_modules>
```

## Calls that work

### 1. Parse

```rust
let r = Source::from_str(src, SourceType::ts().with_module(true), &allocator)
    .parse_with_options(ParseOptions { preserve_parens: true, ..Default::default() });
let program: Program = r.program;
for e in r.diagnostics { eprintln!("{}", e.render_with_source_code(src)); }
```

`Source` is in `oxc::parser`. A fatal error gives an empty `program`, so check `diagnostics`. The parser does not find all errors: `let x = 1; let x = 2;` parses clean. `SemanticBuilder::new_compiler()` reports it.

### 2. Collect sites

Implement `oxc::ast_visit::VisitJs`, not `Visit`. `VisitJs` skips type grammar and still walks `x as T`, decorators and namespace bodies.

Do the work in `visit_expression`. These positions never reach `visit_expression`, so they need no special case: directives, import and export sources, import attributes, string property keys, enum member names, tagged template quasis.

Override these to skip or adjust:
- `visit_ts_enum_declaration`: skip. A switch in an initializer makes it non-constant.
- `visit_import_expression`: skip a string literal source, or the dependency is lost.
- `declare` namespaces, `declare module`, `declare global`: `VisitJs` still visits them.
- `visit_if_statement`, `visit_while_statement`, `visit_do_while_statement`, `visit_for_statement`, `visit_conditional_expression`: mark the test.
- Constructor bodies of derived classes: not wrapped, because of `super()`.

For optional chains the site is the whole `ChainExpression`. Mutate `?.` and methods on its spine there. A wrapper inside the spine breaks short-circuit.

Two mutants can have the same span, for example a test `a < b` and the operator `<`. Merge them into one site.

| | Files | Sites | Mutants | Bytes in | Bytes after splice |
|---|---:|---:|---:|---:|---:|
| Source | 860 | 8265 | 11235 | 1578187 | 1820179 |
| Spec | 711 | 43321 | 44267 | 1678821 | 2366488 |

Maximum nesting depth is 11. The operator list is not the full StrykerJS list.

### 3b. AST rewrite (recommended)

```rust
let b = AstBuilder::from_program(&allocator, &program);          // oxc::ast::builder
impl<'a> VisitJsMut<'a> for Rewriter<'a, '_> {
    fn visit_expression(&mut self, e: &mut Expression<'a>) {
        // if e.span() is the next site:
        let arms = site.mutants.iter().map(|m| mutate(e.clone_in(allocator), m.op)).collect::<Vec<_>>();
        walk_js_mut::walk_expression(self, e);                   // instruments nested sites
        let mut out = e.take_in(&self.b);
        for (i, arm) in arms.into_iter().enumerate().rev() {
            out = Expression::new_conditional_expression(site.span, mu_is(first_id + i), arm, out, &self.b);
        }
        *e = out;
    }
}
```

`mu_is` uses `Expression::new_binary_expression(SPAN, Expression::new_identifier(SPAN, "MU", b), StrictEquality, Expression::new_numeric_literal(SPAN, id, None, b), b)`.

- Clone the arms before the walk. Then each arm holds the original nested code, and only the last arm holds nested switches.
- Block form: `{ if (MU === id) {} else { ...body } }`, after the directives.
- The collector and the rewriter visit in the same order, so a cursor into the site list replaces a map lookup.
- `ChainElement` is not `Expression`. Convert with `Expression::from(chain.expression)`, edit, then `into_chain_element()`. If no `?.` is left, do not make a `ChainExpression`.

### 3a. Text splice

`src/splice.rs`. Copies the source and records `Segment { out, orig, len }`. Needs a second parse.

### fold

`src/fold.rs`, 50 lines with `VisitMut`. Replace each `MU === n ? a : b` with one arm. If the only statement in a block is the `MU` `if`, replace the block body with one arm. Compare with `oxc::span::ContentEq::content_eq`, which ignores spans, node ids and raw literal text. Parse both sides with `preserve_parens: false`.

### 4 to 6. Transform, module runner, codegen with map

```rust
let mut options = TransformOptions::default();                   // ESNext, no lowering
options.typescript.only_remove_type_imports = true;              // tsconfig verbatimModuleSyntax

let scoping = SemanticBuilder::new_compiler().with_enum_eval(true).with_excess_capacity(1.0)
    .build(&program).semantic.into_scoping();                    // after the rewrite
let r = Transformer::new(&allocator, path, &options).build_with_scoping(scoping, &mut program);
let deps = ordered_deps(&program);                               // before the module-runner step
let (dep_set, dynamic) = ModuleRunnerTransform::new()            // oxc::transformer_plugins
    .transform(&allocator, &mut program, r.scoping);
let out = Codegen::new().with_options(CodegenOptions {
    source_map_path: Some(path.into()),                          // no path, no map
    comments: CommentOptions::disabled(),
    ..Default::default()
}).build(&program);
let (code, map) = (out.code, out.map.unwrap().to_json_string());
```

Output for `fixtures/src/entry.ts`, shortened:

```js
Object.defineProperty(__vite_ssr_exports__, "minus", { enumerable: true, configurable: true, get() { return __vite_ssr_import_2__.sub; } });
Object.defineProperty(__vite_ssr_exports__, "default", { enumerable: true, configurable: true, get() { return main; } });
const __vite_ssr_import_0__ = await __vite_ssr_import__("@lib/math", { importedNames: ["default", "add"] });
const __vite_ssr_import_1__ = await __vite_ssr_import__("./lib/math.js");
const __vite_ssr_import_3__ = await __vite_ssr_import__("./lib/extra");
__vite_ssr_exportAll__(__vite_ssr_import_3__);
const lazy = () => __vite_ssr_dynamic_import__("./lib/extra");
count += (0, __vite_ssr_import_0__.add)(i, -x);
// import.meta.url -> __vite_ssr_import_meta__.url
```

**Dependencies.** The transform returns `(static, dynamic)` as `FxHashSet<JSStr>`, so the order is lost. Read the order from `program.body` after the TypeScript transform: the `source` of `ImportDeclaration`, `ExportFromDeclaration` and `ExportAllDeclaration`. This list equals the `deps` of Vite 7.3.6 `moduleRunnerTransform`, in order, on 1571 of 1571 files. Dynamic imports appear only when the source is a string literal.

**Source map.** With the rewrite, original nodes keep their spans, so codegen maps directly to the original TS. No compose step.

### 7. Resolve

```rust
Resolver::new(ResolveOptions {
    tsconfig: Some(TsconfigDiscovery::Auto),
    extensions: vec![".ts", ".mts", ".tsx", ".js", ".mjs", ".jsx", ".json"],      // as String
    extension_alias: vec![(".js", vec![".ts", ".tsx", ".js"]), (".mjs", vec![".mts", ".mjs"])],
    condition_names: vec!["node", "import", "module", "default", "development"],
    main_fields: vec!["module", "main"],
    builtin_modules: true,
    ..Default::default()
}).resolve_file(importing_file, specifier)
```

- `TsconfigDiscovery::Auto` works only with `resolve_file`, not with `resolve(directory, ..)`.
- A Node builtin is returned as `Err(ResolveError::Builtin { .. })`.

| Root | Requests | Resolved | Builtin | Failed |
|---|---:|---:|---:|---:|
| `corpus/es-toolkit/src` | 4317 | 3594 | 10 | 713 |
| `spikes/harness/es-toolkit/src`, the same files with `node_modules` | 4317 | 4307 | 10 | 0 |
| `fixtures/src`, with tsconfig `paths` | 5 | 5 | 0 | 0 |

The 713 failures are `vitest` (711) and `fast-check` (2). The corpus has no `node_modules`. The corpus tsconfig has no `paths`, so only the fixture covers `paths`.

All 4317 requests, one thread: 3.6 ms with a new cache, 1.0 ms with a warm cache (medians, n=20 and n=19).

### 8. oxc_semantic

| Task | Needed? |
|---|---|
| Type position or value position | No. `VisitJs` decides by grammar. |
| Collect, rewrite, fold | No |
| `Transformer`, `ModuleRunnerTransform` | Yes. Both take a `Scoping`. |
| Duplicate declarations and other early errors | Yes, `new_compiler()` |
| Undeclared identifier under `typeof` | Yes. `scoping.get_reference(ident.reference_id.get().unwrap()).symbol_id().is_none()` |

Build it once, after the rewrite. The corpus has 38 `typeof` on undeclared names, for example `SharedArrayBuffer`, `Blob`, `window`. A build before the rewrite is needed only if a mutation rule must know this.

## Checks on the corpus

| Check | Result |
|---|---|
| Parser, semantic and transform diagnostics after instrumentation, both ways | 0 in 1571 files |
| Splice AST = rewrite AST | 1571 of 1571 |
| Final code equal | 1571 of 1571 |
| `fold(none)` = original | 1571 of 1571 |
| `fold(m)` = text mutant | 55502 of 55502 |
| Control: `fold(m)` = original | 0 of 55502 |
| Modules that load in Node through a small module registry, `MU = 0` | 860 of 860, 2403 exports, same export keys as not instrumented |

The Node check loads modules. It does not run the test suite.

## Splice or rewrite

| | Splice | Rewrite |
|---|---|---|
| Full pipeline, 1 thread, median | 71.8 ms | 53.1 ms |
| Instrument step only | splice 2.7 + second parse 10.5 + span repair 8.3 ms | 2.6 ms |
| Source map | Needs work, see below | Direct |
| Nested sites | Correct | Correct |
| `fold` | Same code, after a second parse | Same code, on the AST in memory |
| Precedence | You must add parentheses | Codegen adds them |
| ASI | You must add `;` | No problem |

Source map for splice, with the rewrite map as reference (344291 mapped tokens):

| Method | Same original position | Cost |
|---|---:|---|
| Move spans back to original offsets before codegen | 96.0% | 8.3 ms |
| `map.compose(splice_map)`, one token per segment and line | 31.1% | 16.5 ms |

All of the 4.0% are closing brackets of inserted `[]` and `{}`. `compose` returns the position of the nearest earlier token and adds no column offset, so a coarse first map loses columns.

## Throughput

Apple M4 Pro, 8 performance and 4 efficiency cores. Release, fat LTO, 1 codegen unit, system allocator. Sources are in memory. Each sample is one pass over all files, n=15 after one warm-up pass. The allocator is reset between files. Includes map JSON. Load average was 8 to 11 from the other spikes, so the values for more than one thread are noisy: compare the minimum values.

1571 files, 3.257 MB:

| Mode | Threads | Min ms | Median ms | Median files/s | Median MB/s |
|---|---:|---:|---:|---:|---:|
| No instrumentation | 1 | 33.1 | 34.0 | 46193 | 95.8 |
| Rewrite | 1 | 51.4 | 53.1 | 29602 | 61.4 |
| Rewrite | 4 | 15.7 | 21.2 | 73953 | 153.3 |
| Rewrite | 8 | 10.2 | 17.9 | 87637 | 181.7 |
| Rewrite | 12 | 9.0 | 12.1 | 129437 | 268.3 |
| Splice | 1 | 69.7 | 71.8 | 21889 | 45.4 |
| Splice | 12 | 10.6 | 14.4 | 109438 | 226.9 |
| Splice with `compose` | 1 | 79.9 | 83.1 | 18915 | 39.2 |

860 source files only, 1.578 MB: rewrite 15.6 ms on 1 thread, 7.1 ms on 12 threads (medians).

Rewrite stages, 1 thread, medians in ms: parse 8.4, collect 2.8, rewrite 2.6, semantic 12.3, transform 5.4, module-runner 5.2, codegen and map 13.3, map JSON 3.0.

`mimalloc` (separate run, `--features mimalloc`): rewrite 48.1 ms on 1 thread, 9.9 ms on 12 threads (medians).

Read of all files from a warm page cache, one thread: 22.8 ms median. This is more than two times the parse time.

## Gotchas

1. **An operator token edit is not the mutant you want.** `a || b || c` with the outer `||` changed to `&&` becomes `a || b && c`, which is `a || (b && c)`. The correct mutant is `(a || b) && c`. This, plus a missing pair of parentheses around the site, gives a different AST or a syntax error for 98 of 55502 mutants. `fold(m) = P[m]` did not find it, because both sides used the same wrong text. The comparison with the AST rewrite found it. **Lemma 1 must define `P[m]` as an AST change, or as text with parentheses.**
2. `(a?.b)()` loses `this`, and `delete a?.b` stops deleting, when the chain is a site. The spike does not exclude them. The corpus has neither. The collector must exclude both.
3. Splice needs `preserve_parens: true`. Without paren nodes, `!(a && b)` gives an argument span without `(`.
4. Splice needs spaces around a binary operator: `v-+v` becomes `v++v`.
5. Splice needs `;` before a statement that starts with a site when the previous statement has no `;`. The corpus has 0 cases. Only `fixtures/hazards.ts` covers it.
6. `ModuleRunnerTransform` writes `Object.defineProperty(__vite_ssr_exports__, ..)`. Vite 7.3.6 writes `__vite_ssr_exportName__(name, () => { try { return x } catch {} })`. The harness must supply `__vite_ssr_exports__`. In an import cycle, a read before initialization throws with oxc and gives `undefined` with Vite.
7. oxc does not hoist `vi.mock` or `vi.hoisted`. vitest does this in its own plugin. The corpus uses neither. Other projects do.
8. `with_enum_eval(true)` is not a default. Without it, enum values are not computed.
9. The output uses top-level `await`. Run it in an `AsyncFunction`. Codegen puts `"use strict"` first only if the source has it.
10. Comments are off in all measurements. Comments with cloned nodes are not tested.
11. `for (;;)` with no test makes no conditional mutant. JSX is not covered, because the corpus has no `.tsx`.
