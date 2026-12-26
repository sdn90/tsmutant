# Harness spike: result

**PASS, with issues.** A plain Node process runs the es-toolkit specs through `@vitest/*` packages on our own registry. 5372 of 5373 tests give the stock vitest result. One more run of a sync test costs about 10 ns over the raw call. One more reload of a spec file costs 30 µs at the median. The issues are in Q7.

Corpus: es-toolkit `e37c4e7`, 711 spec files, 5373 tests (1 skipped). Node 26.13.1, vitest 4.1.10 on vite 7.3.6, oxc-transform 0.164. 12-core Mac shared with three other spikes (load 4 to 13), so expect some percent of noise.

## Numbers

| Q | Quantity | min | p50 | p90 | p99 | max | total |
|---|---|---|---|---|---|---|---|
| Q3 | `b`, all 5369 tests, µs | 1.2 | 10.7 | 38 | 100 928 | 1 005 240 | 17.50 s |
| Q3 | `b`, 5126 sync tests, µs | 1.2 | 10.3 | 29 | 122 | 14 054 | 0.161 s |
| Q3 | `b`, 243 async tests, wall µs | 5.8 | 34 406 | 161 514 | 1 001 210 | 1 005 240 | 17.34 s |
| Q3 | same 243 async tests, CPU µs | 7 | 203 | 733 | 1 001 017 | 1 007 253 | 3.19 s |
| Q4 | `o_x`, 5054 real sync tests, ns (median − median) | noise | 10 | 69 | 431 | noise | |
| Q5 | `r`, 709 spec files, µs | 11 | 30 | 101 | 526 | 738 | 46.8 ms |
| Q5 | part of `r`: project modules only, µs | 0.1 | 2.3 | 32 | 439 | 676 | 24.0 ms |
| Q5 | modules in graph (spec included) | 1 | 4 | 48 | 416 | 459 | |
| Q5 | `r`, the 48 graphs over 300 modules, µs | 259 | 459 | 600 | | 738 | |

| Q4 synthetic test, ns per call | raw min / med | pair min / med | `o_x` min / med |
|---|---|---|---|
| empty sync | 4 / 10 | 15 / 16 | 11 / 6 |
| empty async | 58 / 61 | 563 / 598 | 505 / 538 |
| empty sync with one beforeEach and one afterEach | 5 / 6 | 742 / 779 | 736 / 773 |
| one `expect(1).toBe(1)` | 3215 / 3286 | 3200 / 3284 | below noise |

| Q6 switch form, one switch per operator | min ms | median ms | vs plain | ordinary tests | hot-loop tests |
|---|---|---|---|---|---|
| plain | 131.6 | 135.6 | | 71.7 | 54.3 |
| **data field on a shared object, `__sw.mu`** | 137.7 | 144.2 | **+6%** | 73.0 (+2%) | 60.1 (+11%) |
| `globalThis.__mu` | 141.9 | 145.7 | +7% | 75.1 | 60.3 |
| per-module local `let` | 141.4 | 146.5 | +8% | 72.2 | 63.4 |
| module `let` behind an export getter | 143.8 | 148.8 | +10% | 73.6 | 63.6 |
| 4 switches per operator: field | 145.7 | 149.7 | +10% | 74.1 | 64.8 |
| 4 switches per operator: global | 150.3 | 154.5 | +14% | 79.5 | 64.6 |
| 4 switches per operator: local | 173.3 | 177.1 | +31% | 74.3 | 90.8 |

## Method

| Q | One sample | Samples |
|---|---|---|
| Q2 | One run of each test through `startTests`, then 4 reruns with no reload (2 in order, 1 reversed, 1 shuffled) | 1 + 4 |
| Q3 | One raw call of the test function, promise included, hooks excluded. Value per test is its median. | 20 per sync test, 3 per async test, after 3 warmup passes |
| Q4 real | A loop of 3 to 500 calls, raw then pair. Tests over 2 ms, async, snapshot or hook tests are left out (295 skipped). Negative and very large values are GC noise. | 10 per test |
| Q4 synthetic | A loop of 20 000 calls | 10 |
| Q5 | New registry, all factories run, one `collectTests` call. Value per file is its median. | 20 per file |
| Q6 | Sum over 5079 sync tests of one pass. The switch gets a new inactive id before each pass, because V8 can treat a never-written switch as a constant. | 20 passes × 4 processes for plain, field, global and local, × 3 for the getter form, × 1 for the 4-switch rows. Median column is the median of process medians. |

Q3 to Q6 leave out the 2 happy-dom spec files and the 1 failing test. In Q6, "hot-loop tests" are the tests with "extremely large arrays" or "node:crypto" in the name. Those two columns are the sum of per-test minimums, median of processes.

## Answers

**Q1. Yes, they run standalone.** `@vitest/runner`, `expect`, `spy` and `snapshot` need no Vite server and no worker. Three parts are not in those packages and the shim supplies them: `vi`, the `expect` factory with the snapshot matchers, and fake timers (`@sinonjs/fake-timers`). The stock `vitest` index also imports in plain Node if `globalThis.__vitest_worker__` is a small fake object (`stockindex.mjs`), so a hand-written shim is a choice, not a need.

| API | Uses in spec files | Harness |
|---|---|---|
| `vi.fn` / `vi.spyOn` | 176 / 8 | works |
| `useFakeTimers` / `useRealTimers` / `advanceTimersByTime` | 28 / 28 / 57 | works |
| `vi.resetModules` + `await import()` | 4 + 2 | works |
| `vi.stubGlobal` / `unstubAllGlobals` | 2 / 2 | works |
| `expectTypeOf` | 341 | works, does nothing at run time |
| inline snapshots | 24 | works |
| `onTestFinished` | 30 | works |
| `beforeEach` / `afterEach` / `beforeAll` / `afterAll` | 0 / 3 / 1 / 1 | works |
| `skip`, `skipIf` | 4 | works |
| happy-dom environment | 2 files | works, through vitest's own environment code |
| `vi.mock`, `test.each`, `.concurrent`, file snapshots | 0 | `vi.mock` not built. The rest not exercised. |

Not supported: `vi.mock` family, `vi.hoisted`, `stubEnv`, `expect.poll`, `aroundEach`/`aroundAll`, retry and repeats on reruns, setup files, Vite plugins and aliases.

**Q2. All 711 files load. 5372 of 5373 tests match stock.** All four rerun passes had 0 failures. The one failure class is generated-code text: `util/serialize.spec.ts` compares `Function.prototype.toString()` output with a string that has the `;` that esbuild adds after a block. oxc does not print it.

**Q3.** The median test body is about 10 µs. 99% of the total time is 243 async tests, most of which sleep on real timers. `expect` itself costs about 3.2 µs per call, so a sync body is mostly assertion cost.

**Q4. `o_x` is about 10 ns for sync tests**, 0.5 µs for async tests, 0.75 µs with hooks. This needs our own pair loop. The function that `@vitest/runner` keeps is not usable for reruns (issue 1).

**Q5. `r` is 30 µs at the median and under 1 ms at the maximum.** Running all sync tests on a new instance is not slower than on a reused one (124 / 130 ms against 134 / 140 ms, min / median of 20 passes). Removing the `await` before each static import makes factories synchronous. All 1505 modules accept it, and the total `r` drops from 54.7 to 46.8 ms.

**Q6. Use a data field on a shared object. Cost: about 6% of sync test time, about 11% in hot loops.** Plain itself varied from 133 to 144 ms between processes, so the total is good to a few percent. Field and global are equal within noise at one switch per operator. Local and getter are about 5% slower than field in hot loops. At four switches per operator the local `let` is clearly the worst. 2207 operators, source size +14%. StrykerJS default operators add more switches than this, and that density is not measured.

**Q7. Issues for the design.**

1. **`getFn(test)` leaks.** Each call adds an abort listener that is never removed. Cost per call grew from 3.6 µs to 66 µs over 12 000 calls. Keep the raw handler at collection instead.
2. **`runTest` and `setCurrentTest` are not exported.** The harness must own the pair loop, the current test, `onTestFinished`, and the timeout. That code can drift from vitest.
3. **The floor is not CPU time divided by cores.** 17.3 of 17.5 s is in async tests, and only 3.2 s of that is CPU. Three tests spin for 1 s each on the clock. Workers for sleeping tests can exceed the core count.
4. **A killed mutant can poison the realm, and level 1 does not always repair it.** A failed assertion skips the cleanup lines after it. In a real loop over 1992 mutants, 13 left state that broke later runs with no mutant. For 3 of them (`isBuffer` ×2, `isBlob`) a global stays deleted after a reload, so they need level 2 or a repair of globals. For 8 (`memoize` ×4, `template` ×4) a reload was enough. For 2 (`keysIn`, `transform`) a second run of the tests was enough.
5. **Level 0 gives wrong verdicts for load-time mutants**, as Lemma 4 says. 2 of 1992 verdicts differed (`sortedIndexBy`, `deburr`), both killed at level 1 and survived at level 0.
6. **35 of 2027 mutants made no progress for 5 s.** A sync loop blocks the event loop, so no in-process timeout can stop it. A step counter is necessary. Without it, each one costs a watchdog wait and a process restart.
7. **Lemma 1 misses one observable: function source text.** Code that reads `Function.prototype.toString()` sees the schemata and the printer of the transform.
8. **Hooks at suite level run once in stock vitest.** `afterAll` has already run when a single test runs again. The harness runs `beforeAll` and `afterAll` around each pair, which is correct for a test alone and slower for costly setup.
9. **Fake timers replace the clock.** The harness must keep its own references to `hrtime`, `performance.now` and `setTimeout` before a spec loads. The first version of this spike measured negative times.
10. **Barrel imports make level 1 costly relative to one test.** 48 files pull over 300 modules, and `r` is about 460 µs there against a 10 µs body. Level 1 everywhere costs 47 ms per full pass, against 161 ms of sync test bodies.
11. **`vi.mock` needs hoisting.** The oxc module-runner transform does not do it, and this corpus has no use of it, so nothing here proves it.
12. **`b` in stock vitest is not the lowest possible floor.** `expect` copies property descriptors on each call. A plain counter cut `expect(1).toBe(1)` from 3.3 to 1.4 µs.

An early version of the getter form redefined a data property as a getter on the shared object. Hot-loop time went from 55 to 498 ms. The cause is not investigated.

### The mutant loop (issues 4 to 6)

`loop.mjs` uses the 2207 single-operator mutants. For each one it runs the sync tests of the spec file next to the module: at level 0, then with no mutant, then at level 1. 180 mutants have no result, because their module has no such spec file or no sync tests. 1992 mutants finished with 29 192 pairs and 1677 kills at level 1. Median cost per pair was 14 µs for survivors. sha256 mutants take most of the total time.

## Choices

- Transform: `oxc-transform`, `transformSync` for TS to JS, then `moduleRunnerTransformSync` (marked deprecated, "only works for Vite").
- Modules compile with `vm.runInThisContext` as plain functions in the main realm.
- `yarn install` used the node-modules linker and no build scripts.
- Stock baseline: `vitest run --dir src`. Without `--dir`, the corpus config also collects test files in `node_modules`.

## Run again

```sh
cd spikes/harness
node q2.mjs                                   # Q1, Q2 (needs stock-1.json)
node measure.mjs b 20                         # Q3
node measure.mjs ox 10                        # Q4, FAST_EXPECT=1 for the cheap expect
node measure.mjs r 20                         # Q5, ASYNC=1 for async factories
node measure.mjs reuse 20                     # Q5, reused against new instance
TOGGLE=pass node schemata.mjs field 1 20      # Q6: plain | global | field | local | moduleLet, density, passes
node loop.mjs                                 # Q7 mutant loop, several minutes
node pollution.mjs 440                        # Q7 one mutant, levels 0 and 1
# stock baseline
cd es-toolkit && node_modules/.bin/vitest run --dir src --reporter=json --outputFile=../stock-1.json
```

Setup from zero: copy the corpus to `es-toolkit/`, run `YARN_NODE_LINKER=node-modules YARN_ENABLE_SCRIPTS=false yarn install` there, and run `npm install --ignore-scripts` in `tool/`.
