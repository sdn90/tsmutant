# Stock vitest spike: result

**Recommendation: PASS. Drive stock vitest through `createVitest`, and wrap the worker of the project's pool so that the worker process stays alive between runs.** Without the wrapper, a mutant run costs 50 to 80 ms, and `isolate: false` does not help. With the wrapper, a run of the same small spec file costs about 3 ms on a calm stretch and about 5 ms at load 16. The current tsmutant loop costs about 0.8 ms.

| Item | Use |
|---|---|
| Pool | The project's own `forks` or `threads`, in a `PoolRunnerInitializer` (`warm-pool.mjs`, 117 lines). The two pools have no measurable difference when warm. |
| Isolation | `isolate: true`. In a warm worker, this makes vitest evaluate all project modules again for each file, in the same process. |
| Parallel work | One process with one vitest instance for each lane. One instance runs one `runTestSpecifications` call at a time. |
| Active mutant, step budget | `project.provide('tsmutant', …)` before each run, `inject('tsmutant')` in a setup file |
| Test selection | `project.createSpecification(path, { testIds })` |
| Stop at the first failure | `skip()` in a `beforeEach` of the setup file. `bail: 1` is the alternative. |
| Coverage for each test | `task.meta` in an `afterEach` of the setup file, `testCase.meta()` in the main process |
| Virtual clock | `execArgv: ['--import', clock]` for the semantics of the current loop |
| Endless code | Step counter first, `testTimeout` for each run second, a kill of the worker from the main process third |
| Worker life | Start a new worker each 500 runs, because memory grows |

Estimate for each mutant run: **3 to 5 ms for a spec file with few modules, 15 to 20 ms for a spec file that loads 414 modules.** A new worker each 500 runs adds about 0.2 ms to the mean. This is a projection from the tables below. No full mutation run was done.

## Numbers

Wall time in ms of one `runTestSpecifications` call with one spec file. Each row has 5 rounds, and each round starts new processes. The rounds go through all rows of a group in turn. Warm-up runs are not in the numbers. "4 workers" means 4 processes at the same time, each with its own vitest instance and 1 worker. The value is the time that one lane sees, not the time divided by 4.

Every run checks that the expected number of tests passed. There were 0 failed runs in all rows.

| Pool | Isolation | Workers | Runs | Median | Range | Median of each round and lane | Load, 1 min |
|---|---|---|---|---|---|---|---|
| `forks` | on | 1 | 250 | 76.3 | 70.5 to 111 | 74.6 to 79.4 | 15 to 23 |
| `forks` | on | 4 | 1000 | 80.2 | 73.2 to 206 | 78.0 to 93.6 | 14 to 23 |
| `forks` | off | 1 | 250 | 76.9 | 68.9 to 182 | 74.7 to 91.9 | 14 to 22 |
| `forks` | off | 4 | 1000 | 87.5 | 73.6 to 183 | 78.2 to 112 | 14 to 20 |
| `threads` | on | 1 | 250 | 52.3 | 48.1 to 175 | 50.1 to 54.9 | 14 to 20 |
| `threads` | on | 4 | 1000 | 56.4 | 51.7 to 72.1 | 54.6 to 60.0 | 14 to 20 |
| `threads` | off | 1 | 250 | 52.5 | 48.8 to 68.2 | 51.2 to 54.1 | 13 to 20 |
| `threads` | off | 4 | 1000 | 57.3 | 52.4 to 93.3 | 55.9 to 60.4 | 13 to 21 |
| warm `forks` | on | 1 | 250 | 5.0 | 2.8 to 45.0 | 3.2 to 6.7 | 13 to 20 |
| warm `forks` | on | 4 | 1000 | 5.8 | 3.4 to 104 | 3.9 to 7.9 | 13 to 20 |
| warm `threads` | on | 1 | 250 | 4.6 | 2.7 to 84.0 | 3.0 to 7.5 | 13 to 19 |
| warm `threads` | on | 4 | 1000 | 5.8 | 3.2 to 97.0 | 3.8 to 9.2 | 13 to 19 |
| warm `forks`, setup file | on | 1 | 250 | 4.8 | 3.0 to 48.4 | 3.6 to 9.8 | 13 to 20 |
| warm `forks`, setup file | on | 4 | 1000 | 6.6 | 3.7 to 128 | 4.4 to 10.1 | 13 to 20 |
| warm `threads`, setup file | on | 1 | 250 | 5.4 | 2.8 to 26.8 | 3.1 to 9.7 | 13 to 19 |
| warm `threads`, setup file | on | 4 | 1000 | 6.4 | 3.4 to 97.6 | 3.9 to 9.4 | 13 to 19 |
| warm `forks`, setup file, all 68 files | on | 1 | 340 | 3.8 | 1.4 to 357 | 1.9 to 5.4 | 13 to 20 |
| warm `forks`, setup file, all 68 files | on | 4 | 1360 | 4.1 | 1.7 to 362 | 2.6 to 6.2 | 13 to 19 |
| warm `threads`, setup file, all 68 files | on | 1 | 340 | 3.6 | 1.1 to 368 | 1.5 to 4.6 | 13 to 19 |
| warm `threads`, setup file, all 68 files | on | 4 | 1360 | 4.0 | 1.4 to 359 | 2.1 to 5.1 | 13 to 19 |

The spec file is `src/array/chunk.spec.ts` (5 tests, 2 project modules) unless the row says "all 68 files".

A second measurement alternated the 4 pools with the setup file, 1 worker, 250 runs each, at load 59 to 93: `forks` 95.4, `threads` 67.5, warm `forks` 6.6, warm `threads` 7.0. The order is the same.

**The machine was not idle.** Other work ran on it all the time. The warm rows are sensitive to this: the lane medians differ by a factor of 2 to 3. In sequences of 1000 runs, the median was 2.6 to 4.0 ms for the first 3000 runs (`out/memory.txt`, `out/memory-variants.txt`), and 8 to 11 ms in one process at load 40 to 50. Do not use the warm rows to compare settings that differ by less than 2 times.

### Where the time goes

Medians in ms.

| Part | `forks` | `threads` | Source |
|---|---|---|---|
| Before the worker starts | 0.5 | 0.2 | `cost-parts.mjs`, 100 runs |
| Worker start, with the load of vitest | 65.5 | 31.4 | `cost-parts.mjs` |
| Run in the worker | 32.1 | 19.5 | `cost-parts.mjs` |
| Report after the run | 0.1 | 0.1 | `cost-parts.mjs` |
| Total | 99.3 | 51.2 | `cost-parts.mjs` |

The `forks` column came from a busy moment. An earlier sequence of 100 runs gave 50.5 for the worker start, 21.3 for the run, and 71.7 in total.

| Part of a warm `forks` run with the setup file, 1 worker | ms |
|---|---|
| Setup file | 0.7 |
| Load of the spec file and collection | 0.7 |
| Tests | 2.0 |
| The rest: messages between the processes, vitest state (by subtraction) | 1.4 |

The limiter of a stock run is the start of the worker, then code in the worker that is not yet compiled by the JIT. The tests of `chunk.spec.ts` take 9 ms in a new worker and 2 ms in a warm one.

### Cost to load the modules again

Warm pools with the setup file, 1 worker, 250 runs in each cell, load 16 to 22. The value is median (range).

| Spec file | Project modules | Pool | All modules again | No module again |
|---|---|---|---|---|
| `src/array/chunk.spec.ts` | 2 | `forks` | 4.7 (2.8 to 7.5) | 4.9 (2.5 to 18.0) |
| `src/array/chunk.spec.ts` | 2 | `threads` | 4.3 (2.7 to 21.9) | 4.0 (2.6 to 31.8) |
| `src/compat/string/template.spec.ts` | 414 | `forks` | 14.9 (11.9 to 30.8) | 8.2 (5.1 to 46.4) |
| `src/compat/string/template.spec.ts` | 414 | `threads` | 15.5 (13.2 to 104) | 7.8 (5.7 to 54.2) |

The reload of 414 modules costs about 7 ms, or 17 µs for each module. For 2 modules it is below the noise.

### Many files in one call

One `runTestSpecifications` call with all 68 files, stock pools, 5 calls after 1 warm-up call. Each call passed all 309 tests. The value is ms for each file (wall time divided by 68).

| Pool | Isolation on, 1 worker | On, 4 workers | Off, 1 worker | Off, 4 workers |
|---|---|---|---|---|
| `forks` | 83.7 (80.5 to 84.1) | 23.1 (22.8 to 23.6) | 13.6 (13.2 to 13.9) | 6.4 (6.2 to 6.7) |
| `threads` | 59.2 (58.3 to 63.3) | 18.4 (18.0 to 18.5) | 12.3 (11.8 to 12.5) | 5.7 (5.7 to 5.8) |

About 5 of these files wait on real timers, so the values with isolation off are mostly wait time.

### Memory of a warm worker

| Worker | Memory (RSS) at run 1000, 3000, 5000 | Median ms at the same points |
|---|---|---|
| Default | 289, 1233, 2790 MB | 2.6, 3.3, 4.7 |
| `--max-old-space-size=256` | 188, 273 MB, not measured | 2.8, 3.5, not measured |
| New worker each 500 runs | 221, 194 MB, not measured | 2.8, 3.4, not measured |

After a forced garbage collection at run 3000, the worker keeps about 100 MB of heap, against 10 MB in a new worker. So vitest keeps about 30 KB for each run, and the rest is garbage that V8 collects late. The cause of the 30 KB is not known.

## Answers

**1. Cost of each run.** 76 ms with `forks` and 52 ms with `threads`. Isolation off changes nothing: vitest stops the worker when its queue is empty, so each call starts a new worker. The start of the worker is about two thirds of the cost. A `PoolRunnerInitializer` that keeps the stock worker alive removes that part and leaves about 3 to 5 ms.

**2. Module state.** With isolation off and one worker, vitest does **not** evaluate project modules again. Two files in one call shared a module with load count 1. In a warm worker with isolation off, the second and third runs still saw the mutant number of the first run. The spec file itself is always evaluated again. Three ways force a reload, and all give load counts 1, 2, 3 and the correct mutant number at load time:

- `isolate: true` in the config that the worker gets. This is the cheapest to write, and it reloads all project modules.
- `vi.resetModules()` in the first setup file. It uses public API only, and also works with isolation off.
- `vitest.watcher.invalidates.add(path)` for the module **and each module that imports it**. The module alone is not enough: the importer keeps the old one. Its time was not measured.

**3. Control channel.** All of a to e work in `forks`, `threads`, `vmForks`, `vmThreads`, and in the warm `forks` and `threads`.

- a. `project.provide(key, value)` before the run, and `inject(key)` in a setup file. The setup file runs again for each run, before the spec file and the project modules load.
- b. `createSpecification(path, { testIds })` or `{ testNamePattern }`. The tests run in file order, also when the ids are in reverse order. An id is the position of the test in the file, so it stays the same while the file collects the same tests.
- c. `skip()` in a `beforeEach` of the setup file, when the previous test has the final state `fail`. The check must be in `beforeEach`: `it.fails` and `retry` change the state after `afterEach`. `bail: 1` also works, but the tests that did not run have the state `pending`, and it cancels all tasks of the vitest instance.
- d. `task.meta` works. A reporter gets it in `onTestCaseResult(testCase)`, and it is also in the result of the run. `provide`/`inject` goes only from the main process to the worker.
- e. `testModule.children.allTests()` gives `fullName`, `id`, and `result().state` (`passed`, `failed`, `skipped`, `pending`). `fullName` puts ` > ` between the parts, but `testNamePattern` matches names with a space between the parts.

One mutant in `src/array/chunk.ts`, inserted by a Vite plugin, went through the complete channel. With mutant 0 all 5 tests passed. With mutant 1 the third test failed and the last 2 were skipped. With mutant 0 in the same worker all 5 passed again.

**4. Virtual clock.** Yes, in `forks` and in `threads`: `execArgv: ['--import', file]` runs before vitest loads. Vitest then takes its own timers **after** our code, so its test deadlines and its 100 ms report timer also use the replaced `setTimeout`. This is the rule of the current design (deadlines are timers of the clock). A setup file is the other choice: vitest has then already saved the real timers, a 2000 ms sleep takes 2 ms, and a 1000 ms deadline still takes 1000 ms. `node:timers` and `node:timers/promises` also work in both ways, with `syncBuiltinESMExports()`.

**5. Runaway mutants.**

| Case | Result | Time | Worker for the next run |
|---|---|---|---|
| Step counter throws in an endless loop | The test fails with our message | 2 ms in the test | Same worker, all tests pass |
| The code under test catches that error | The test **passes** | | Same. The setup file must record the overrun (`task.meta.isOverBudget`). |
| A promise that never resolves | `Test timed out in 5000ms.` | 5.0 s, the default `testTimeout` | Same worker, all tests pass |
| Same, with a limit of 200 ms for this run | `Test timed out in 200ms.` | 0.2 s | Same worker |
| Same, but the test has its own limit of 3000 ms | The limit of the test wins | 3.0 s | Same worker |
| An endless loop with no step counter | Vitest does not stop it. We kill the worker after 1000 ms. | 1.0 s | A new worker. The next run takes 40 to 180 ms and passes. |

Two ways set the limit for each run: `vi.setConfig({ testTimeout: inject('testTimeout') })` in a setup file (all 4 pools), or `project.config.testTimeout = ms`, which the warm pool sends with each run. After a kill, the tests of that file have the state `pending`, and `unhandledErrors` has `Worker exited unexpectedly`.

## API that worked

From `vitest/node`: `createVitest(mode, options, viteOverrides)`, `vitest.getRootProject()`, `project.createSpecification(path, { testIds, testNamePattern })`, `vitest.runTestSpecifications(specs)`, `project.provide`, `vitest.close()`, `ForksPoolWorker`, `ThreadsPoolWorker`, the option `pool: { name, createPoolWorker }`, the reporter method `onTestCaseResult`, `testModule.children.allTests()`, `testModule.diagnostic()`, `testCase.result()`, `testCase.meta()`.

In the worker: `inject`, `beforeEach`, `afterEach`, `task.meta`, `skip`, `vi.setConfig`, `vi.resetModules`.

Options: `setupFiles`, `provide`, `execArgv`, `bail`, `isolate`, `testTimeout`, `cache: false`, and `cacheDir` of Vite, so that nothing is written in the project.

**Risk:** the pool worker classes are marked `@experimental`. The warm pool also depends on the messages `start`, `started`, `run`, `testfileFinished`, `stop` and `stopped`, and it adds `config` to the `run` message. These are internals of 4.1.10. Pin the vitest versions that we test, and keep the stock pool as the fallback.

## Does not work

- `isolate: false` as a way to keep the worker between calls.
- A second run at the same time in one vitest instance. The source shows that one instance has one current run, and that results are stored by file. This is read, not run.
- `testTimeout` against a loop that blocks the thread, or against a test with its own limit.

## Unknown

- Tests that leave state in the process (globals, timers, listeners). A warm worker keeps it, as the current loop does. All 309 tests of `src/array` passed in a warm worker, but the rest of es-toolkit was not run.
- The warm wrapper around `vmForks`, `vmThreads`, a DOM environment, or the Cloudflare pool. The interface is the same, but no run was done.
- The full virtual clock in a stock worker. Vitest messages between the processes are not timers, and the clock could skip time while a test waits for one of them, for example a dynamic `import()`.
- `vi.mock`, snapshots, coverage, `test.concurrent` with the stop in `beforeEach`, and more than one vitest project in one config.
- vitest versions other than 4.1.10.

## Reproduce

Environment: Apple M4 Pro, 12 cores, macOS 27, Node 26.13.1, vitest 4.1.10, es-toolkit in `TSMUTANT_CORPUS`.

```sh
node bench.mjs stock
node bench.mjs warm
node bench.mjs reload
node bench.mjs compare
node cost-parts.mjs
node batch.mjs
node memory.mjs 0
node load-count.mjs
node control.mjs
node clock.mjs
node runaway.mjs
node timeout.mjs
```

The output of each script is in `out/`. The groups `stock`, `warm` and `reload` in `out/` ran with 10 warm-up runs. `bench.mjs` now uses 100 for the warm pools, as `compare` did. `out/memory.txt` is from an earlier form of `memory.mjs` with 5000 runs and `setup.mjs`.
