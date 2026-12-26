# Instrumented TypeScript through the project's Vite pipeline

The code in the repository replaced this spike: the command is `tsmutant instrument`, the plugin is in `harness/stock/plugin/`, and the fixture is in `harness/tests/stock-plugin/fixture/`. The scripts that this page names are not published.

Correction: oxc 0.164.0 prints `(c as Foo) & d` correctly. It loses the operand in `a == (c as Foo) & d`, `a === (c as Foo) | d`, `a & (c as Foo) & d` and `(a ^ (c as Foo)) | d`. The syntax error in `(c as Foo) < d` is real.

## Recommendation

Go. Stock vitest runs the instrumented program with equal test results, in both builds.

- **Hook:** use `transform` with `enforce: 'pre'` and `order: 'pre'`. Do not use `load`.
- **Handover:** the Rust core writes one text file and one source map for each module and build, and a manifest that maps the module path to them. The plugin reads them when Vite asks for the module. The core resolves no import and strips no type.
- **Switch:** the plugin adds an import of the switch module at the end of each instrumented module, and a setup file at the start of `test.setupFiles`. Both are necessary.
- **Changes in the Rust core:**
	1. Print TypeScript with comments and with a source map.
	2. Remove `as`, `satisfies` and `<T>x` casts before the print. The printer of oxc 0.164.0 drops parentheses that they need.
	3. Copy the program with its node ids, or all comments disappear.
- **The plugin must also** keep project modules out of the dependency optimizer of Vite, add itself to each entry of `test.projects`, and put the instrumented text in the cache key of vitest. Without these, project code runs with no mutants and no error shows it.

Environment: Apple M4 Pro, 12 cores, macOS, Node 26.13.1, vitest 4.1.10. es-toolkit runs on Vite 8.1.3, the fixture on Vite 8.0.0 and on Vite 7.3.6. The machine was busy (load average 13 to 39).

## 1. Instrumented TypeScript

The spike adds the hidden command `tsmutant build-typescript <project> --out <dir>`. It parses, collects the sites, instruments, and prints. All 1,679 es-toolkit modules take 0.37 s (1 run). The changes in `src/`:

| File | Change |
|---|---|
| `src/modules/typescript.rs` | New. Writes the texts, the maps and the manifest, and removes casts |
| `src/mutants/source.rs` | New function `print_with_map` |
| `src/mutants/instrument.rs` | `clone_in` becomes `clone_in_with_semantic_ids` |
| `src/cli.rs`, `src/modules/mod.rs` | The hidden command |

The output of `tsmutant build` on es-toolkit is byte for byte the same before and after the `instrument.rs` change. `cargo test` passes (198 tests, corpus included), and so does `cargo clippy`.

TypeScript 5 reports no syntax error in the 2 builds of the 1,679 modules. A file with 50 lines of less common syntax (enums, namespaces, decorators, parameter properties, overloads, `accessor`, `using`, generic arrows in `.tsx`) keeps its syntax. What the text does not keep:

- **Casts.** `(c as Foo) & d` prints as `c as Foo & d`, which is a cast to the type `Foo & d`: the operand disappears without an error. `(c as Foo) < d` prints as `c as Foo < d`, a syntax error. es-toolkit has no such case. Casts have no effect at run time, so the core removes them.
- **Format.** Quotes, line breaks and extra parentheses change. The source map repairs positions.

## 2. The plugin

`plugin.mjs` is the plugin. `load` and `transform` give equal results on the fixture, and cost the same. `transform` is better for one reason: it receives the text that Vite has. If a project plugin supplies another text for a module, the `transform` hook sees that it differs from the text that the Rust core read, and stops with an error. The `load` hook hides the text of the project plugin: `early-load.config.ts` then passes a test that fails in stock vitest. `order: 'pre'` puts the hook before `pre` plugins of the project, so those plugins still change the instrumented text (`early-transform.config.ts`).

The switch needs 2 ways in:

| Only this | Fails for | Error |
|---|---|---|
| Setup file | A project module that a `globalSetup` file imports. It runs in the main process, which has no setup files | `__tsmutant is not defined` |
| Injected import | A loop in `vi.hoisted` of a test file. vitest moves it above all imports | `__tsmutant is not defined` |

The import goes at the end of the module. Imports run first in any position, so directives such as `'use client'` stay first and the source map needs no shift. vitest starts setup files in parallel by default, so the position in the list alone does not guarantee the order.

## 3. Equal results

Stock vitest and both builds give the same result for each test in `src`: 711 spec files, 5,373 tests, 5,372 passed, 1 skipped, **0 differences**. The plugin served 1,505 modules. The 2 DOM files are included and pass. The `serialize` test that differs in the current loop is equal here.

Equal results with no active mutant do not prove that all code is instrumented. The first run also had 0 differences while the 2 entry points `es-toolkit` and `es-toolkit/compat` loaded with no mutants (see question 4).

## 4. Mutants end to end

| Mutant | Kind | Stock vitest on plain source | Plugin |
|---|---|---|---|
| 750 `chunk.ts` `start - size` | Function body | 3 files fail (3, 5 and 3 tests) | Equal |
| 11652 `deburr.ts` `""` in a top-level map | Module load | 2 files fail (4 and 2 tests) | Equal |
| 864 `difference.ts` `undefined` | Arrow function | 10 files fail | Equal |
| 5 `Badge.tsx` `false` | JSX, in the fixture. es-toolkit has no `.tsx` | 1 test fails | Equal |
| 747 `chunk.ts` `index--` | Endless loop | 3 files give no result in 10 s | The same 3 files fail by the step counter |

The 4 es-toolkit mutants have 236 test file runs. The set of failed tests is equal in the 233 runs where stock vitest ends.

A random sample of 40 more mutants (`--sample 40 --seed 7`) has 1,320 test file runs: 0 differences, and 5 runs where stock vitest gives no result and the plugin run fails. In 8 passing runs the fixed budget of 5,000,000 steps for each test was too small (`debounce`, `throttle`, `maxBy`, `minBy`). They are equal with no budget. The product needs the budget from the baseline, as today.

**The sample found one real defect, now fixed.** Mutant 2051 survived in `toPairs.spec.ts` and `toPairsIn.spec.ts`, but stock vitest detects it there. These files import `es-toolkit/compat`, the package's own name. The es-toolkit config lists it in `deps.optimizer.ssr.include`, so Vite bundles that source before plugins see it. The plugin now removes such entries.

## 5. Features that the current loop lacks

`fixture/` uses `vi.mock`, `vi.hoisted`, `resolve.alias`, `vite-tsconfig-paths`, a `.tsx` component, a CSS import, an asset import, `import.meta.env`, a setup file and `globals: true`, and also `globalSetup`, `define`, an automock, `importOriginal`, `vi.resetModules` and a `?raw` import. All 9 tests pass with both builds and no active mutant, on Vite 8.0.0 and Vite 7.3.6, and with the pools `forks`, `threads`, `vmThreads` and `vmForks`.

The 14 mutants of the modules that these tests use ran against stock vitest on plain mutated source, 84 test file runs:

- **Mocked module** (`price.ts`): `mocked.test.ts` does not detect the 2 mutants. `checkout.test.ts` and `actual.test.ts`, which use the real module, do.
- **Aliased modules** (`@/checkout`, `~lib/tax`): detected, equal.
- **Component** (`Badge.tsx`): 5 of 6 detected, 1 survives, equal.
- **2 differences, 1 cause:** a test that imports `price.ts?raw` sees the text on disk, not the mutant. This is the known limit for tests that read source text.

`tsmutant oracle` does not follow aliases, so it found no test file for the mutants of `checkout.ts`. `mutants.mjs` therefore makes its own plain copies for the fixture.

## 6. Source positions

Correct with the map, on Vite 7 and Vite 8. For a failed assertion in a module, an error in a module, and a failed assertion in a test file, line and column equal stock vitest in both builds. With `map: null` they are wrong (`11:108` in place of `12:43`). The oxc source map is enough, and Vite joins it with its own. Code that tsmutant inserts has no position of its own: an error thrown in it shows a nearby line.

## 7. Build cost

The plugin adds about 0.4 s of processor time (15 to 17%) to the transform of 1,567 modules. Median and range of 5 runs for each side, sides in turn, each in a new process, no failed module:

| Side | Processor time | Wall time |
|---|---|---|
| No plugin | 2.51 s (2.41 to 2.60) | 2.05 s (1.37 to 2.74) |
| Baseline build | 2.90 s (2.88 to 3.17) | 2.48 s (2.27 to 2.57) |
| Mutant build | 2.94 s (2.90 to 3.18) | 2.28 s (2.04 to 2.32) |
| Mutant build with the `load` hook | 2.85 s (2.78 to 2.93) | 2.25 s (2.06 to 2.65) |

The wall times overlap, so they show no measurable difference on this busy machine. The known 1.2 s was not reproduced. In a profile of the mutant build, the main thread is idle for 34% of the time, and no single function takes more than 10%. Output grows from 3.70 MB to 4.55 MB.

A cache key for the transformed text must include:

- the instrumented text (it holds the source text, the build, the mutant numbers and the output of this tsmutant version) and the module path
- the resolved Vite config: mode, `define`, `resolve`, environment name, and the plugins with their options
- the versions of Vite, vitest and the plugins (the lockfile)
- each `tsconfig.json` that applies, because it controls JSX, decorators and unused imports
- `NODE_ENV`, the `.env` files and the `VITE_` variables
- each other file that a plugin reads for the module, `import.meta.glob` included. If they are not known, do not cache the module

vitest has a file cache (`experimental.fsModuleCache`). Its key uses plugin names, not the plugin output. Before the fix, a baseline run after a mutant run received the mutant build from that cache. The plugin now adds the instrumented text to the key.

## What does not work or stays unknown

- **`globalSetup` runs one time for each vitest process.** A mutant that it reaches needs a new process, or the mutant that was active first decides the result.
- **`test.projects`:** plugins passed to the Node API do not reach the projects. The plugin adds itself to inline projects and to config file paths. Globs, directories, functions and promises are not handled, and a project from a config file path loses its default name.
- **Dependency optimizer:** only entries that `require.resolve` finds are removed. From the code, an entry with only an `import` condition and an alias to project code are missed. This was not run. The product needs a check that each project module in the graph went through the plugin.
- **Optimizer cache:** the plugin changes the optimizer settings but uses the project's `node_modules/.vite`. The runs of this spike wrote new cache files there in the corpus. The product needs its own `cacheDir`. Files outside `node_modules` in the corpus are unchanged.
- **Early project plugins:** a module that a project `load` hook changes stops with an error. It needs instrumentation of the text that the hook receives, or the status "no verdict".
- **Not tested:** Vite 6, browser mode, the Cloudflare pool, coverage, Vue or Svelte files, `isolate: false`, decorators with metadata at run time.
- **The switch files load TypeScript from `harness/`,** outside the project, so the plugin adds those directories to `server.fs.allow`. The product needs one bundled switch file.

## Reproduce

```sh
cargo build --release
cd spikes/vite-plugin && (cd fixture && npm install)
C=/path/to/es-toolkit; B=../../target/release/tsmutant; O=$(mktemp -d)

$B build-typescript $C --out $O/corpus
for b in stock mutant baseline; do
  node run.mjs --root $C --dir src --build $b --instrumented $O/corpus --report $O/$b.json
done
node compare.mjs $C $O/stock.json $O/mutant.json $O/baseline.json

$B oracle $C --mutants 750,747,864,11652 --limit 10 --out $O/oracle.jsonl
node mutants.mjs --root $C --instrumented $O/corpus --oracle $O/oracle.jsonl

$B build-typescript fixture --out $O/fixture
node mutants.mjs --root fixture --instrumented $O/fixture
node run.mjs --root fixture --instrumented $O/fixture --build mutant --config positions.config.ts --reporter default

$B build-typescript syntax --out $O/syntax
node syntax/check.mjs $C $O/syntax syntax

node transform-cost.mjs $C $O/corpus 5
```

Use real paths for `--root`. Below a path with a symbolic link, such as `/var` on macOS, all test files failed in stock vitest too.
