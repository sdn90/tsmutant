# Spike: mutants inside the Cloudflare Workers pool

## Verdict

**Yes, with limits.** The stock path works with this pool. Stock vitest gives correct verdicts in `workerd`, and the project's vitest config does not change. Each run costs about 260 ms, because vitest 4 starts a new `workerd` process for each run.

A 53-line wrapper around the pool (`fixture/mutation/keepAlive.ts`) keeps one `workerd` process alive. A run then costs about 5 to 11 ms. In 200 runs in random order, the wrapper gave the same test results, reach data and module loads as a new process. The wrapper uses the message protocol between vitest and its pool, which is not a public API.

| Decision | Recommendation |
|---|---|
| Control channel | `project.provide('mutation', { active })` before each run, and `inject('mutation')` in the setup file |
| Order | tsmutant's setup file is first, and `sequence.setupFiles` is `'list'` |
| Data back | `task.meta` for each test, and the `meta` of the file for reach at module load |
| Module reload | Kept worker with `isolate: true`. Vitest then loads all project modules again for each run |
| Storage | `reset()` from `cloudflare:test-internal`, at the top of tsmutant's setup file |
| Endless loop | The step counter. For a loop without a counter, cancel the run 2 times |

Versions: `@cloudflare/vitest-plugin` 1.13.2, `vitest` 4.1.12, `vite` 8.4.6, `miniflare` 5.20261217.1, `workerd` 1.20261217.1, Node 26.13.1, macOS 27.2.1, Apple M4 Pro (12 cores). The plugin declares support for vitest `^4.1.0 || ^5.0.0`.

## Cost of each run

The value is the wall time of one `vitest.runTestSpecifications([file])` call with no active mutant. Each row is 100 runs after 3 warm runs. All rows alternated in one session. Each run was checked for the correct test results and the correct number of module loads.

| Host and pool | Settings | Spec file | Median | p95 | Range | Repeat: median (range) |
|---|---|---|---|---|---|---|
| `workerd`, stock | default (isolate) | unit | 259 ms | 442 | 221 to 923 | |
| `workerd`, stock | default (isolate) | integration | 264 ms | 502 | 225 to 845 | |
| `workerd`, stock | `--max-workers=1 --no-isolate` | unit | 264 ms | 458 | 223 to 848 | |
| `workerd`, stock | `--max-workers=1 --no-isolate` | integration | 270 ms | 518 | 225 to 888 | |
| `workerd`, kept | isolate | unit | 6.5 ms | 20 | 5.1 to 39 | 4.6 (3.5 to 28) |
| `workerd`, kept | isolate | integration | 7.8 ms | 23 | 5.6 to 44 | 6.5 (4.8 to 22) |
| `workerd`, kept | isolate, storage reset | unit | 8.9 ms | 19 | 7.0 to 29 | 7.8 (6.1 to 24) |
| `workerd`, kept | isolate, storage reset | integration | 8.3 ms | 29 | 6.1 to 67 | 6.8 (5.2 to 22) |
| `workerd`, kept | isolate, storage reset | bindings | 12.7 ms | 30 | 8.9 to 60 | 10.7 (8.3 to 39) |
| `workerd`, kept | no isolate, no module reload | unit | 5.7 ms | 17 | 3.9 to 31 | 4.4 (3.6 to 12) |
| `workerd`, kept | no isolate, no module reload | integration | 7.7 ms | 24 | 5.2 to 51 | 5.9 (4.4 to 33) |
| `workerd`, kept | no isolate, reload 1 module | unit | 5.9 ms | 22 | 4.3 to 29 | 4.7 (3.8 to 11) |
| `workerd`, kept | no isolate, reload all of `src` | unit | 6.3 ms | 16 | 4.6 to 69 | 5.1 (3.9 to 13) |
| `workerd`, kept | no isolate, reload all of `src` | integration | 10.0 ms | 32 | 6.7 to 70 | 7.6 (5.9 to 22) |
| Node, stock forks | default (isolate) | unit | 73.7 ms | 97 | 68 to 191 | |
| Node, stock forks | `--max-workers=1 --no-isolate` | unit | 72.9 ms | 92 | 67 to 205 | |

- **Files.** Unit is `totals.spec.ts` (5 tests), integration is `worker.spec.ts` (4 tests), bindings is `bindings.spec.ts` (4 tests).
- **Machine load.** The machine was busy with other builds. `uptime` gave 17.1, 19.0, 11.2 before and 14.2, 17.8, 12.0 after. For the repeat it gave 19.6, 18.1, 12.7 before and 17.2, 17.6, 12.6 after. The high ends of the ranges come from this load.
- **Repeat.** The repeat ran only the kept rows. Before it, the storage reset moved from `beforeAll` to the top of the setup file.
- **Limiter, stock pool.** The start of the worker is the limiter. In a separate session of 30 runs, the median run was 314 ms, and `worker.start()` was 266 ms of it.
- **Limiter, kept worker.** Not profiled. Differences of 1 to 3 ms between the kept rows are smaller than the noise.

## Answers

1. **Control channel.** `provide` and `inject` work in all setups, with a new value for each run and no restart.
	- A virtual module works in the stock pool if its server module is invalidated before each run. With a kept worker it also needs `vitest.watcher.invalidates.add(id)`.
	- A Vite `define` that changes after start has no effect. The internal `project.config.defines` works, but only when a new worker starts.
	- With `sequence.setupFiles: 'parallel'`, a project setup file that imports a source module ran before the mutant was set, and the run failed. With `'list'` it was correct.
2. **Data back.** `task.meta` works, both from the returned test modules and in a custom reporter (`onTestCaseResult`). There was no size limit up to 33 MiB for each test and 165 MiB for each run. In the other direction, a comment in the pool's source says that `workerd` closes a socket that receives a message above 32 MiB.
3. **Module state.** In vitest 4, the stock pool does not reuse a worker between runs, with or without isolation. The Cloudflare document that says so does not describe this case. All modules load again in a new isolate.
	- With a kept worker and `isolate: true`, all project modules load again in the same isolate.
	- With a kept worker and `--no-isolate`, only the spec file loads again, and the load-time mutant is missed.
	- `vitest.watcher.invalidates.add(path)` makes one module load again, but only if the importers of that module also load again. In the integration file, `rates.ts` alone did not reload, because `index.ts` stayed cached.
4. **Cost.** See the table. `--max-workers=1 --no-isolate` does not make a single-file run faster. A kept `workerd` is about 10 times faster than the stock Node pool.
5. **Instrumented code.** Each of the 4 mutants (3 in `totals.ts`, 1 at load in `rates.ts`) fails the expected test, and reach comes back for each test. The step counter stopped the endless loop at step 10,001, the test failed, and the next run passed in the same isolate.
6. **Time.** A 200 ms `setTimeout` takes 200 ms of real time. Vitest fake timers work: `advanceTimersByTimeAsync(60_000)` fires the timer and moves `Date.now()`. `Date.now()` also moves during synchronous work in the local simulator.
7. **Selection and stop.** `createSpecification(file, { testIds })` and `{ testNamePattern }` run only the chosen tests. With `bail: 1` the run stops at the first failed test, and the tests after it have the state `pending`. A failure in one file did not stop a later run of another file.
8. **StrykerJS 10.2.0.** It runs on this fixture. A test in the second run confirmed that the host was `workerd`. Both runs shared the machine with other spike scripts, 1 run each, concurrency 1, 56 mutants:
	- Default settings: 18 s, 12 tests. Stryker's `related` filter left out the 2 spec files that reach the Worker through `exports`.
	- `vitest.related: false`: 35 s, 21 tests (20 and the host check).
	- Both runs: 51 killed, 1 timeout, 4 survived.

## Traps for the implementation

- **Storage stays in a kept worker.** Without a reset, all 5 `bindings.spec.ts` cases gave a wrong result. With the reset at the top of the first setup file, data that a project's setup file seeds stayed in 3 of 3 runs. A reset in `beforeAll` runs after the seed and would delete it (not run).
- **Do not import `cloudflare:test` in the setup file.** From the pool's source, that module also imports the project's main Worker, so every spec file would load all of `src`. `cloudflare:test-internal` has the same `reset` without that import, but it is not documented.
- **Reach at module load belongs to the file.** The main Worker loads inside the first test that calls it. Only "serves a sum" recorded the load-time mutant, but "serves a rate" kills it. Give load-time reach to all tests of the file.
- **A canceled run returns old results.** After a hang and 2 cancels, `testModule` still held the results of the run before it: 5 passed tests. tsmutant must not read the state of a canceled run.
- **A hang without a step counter.** One cancel did not end the run. The second cancel ended it, and the next run passed in a new worker, with both pools.
- **One lane for each vitest instance.** The wrapper keeps one worker, so parallel lanes need one vitest instance each.

## Unknown

- Cost with parallel lanes, and on a real Workers project with many dependencies. This fixture has 5 small modules, so the reload cost is a lower limit.
- `vi.mock`, auxiliary Workers, R2, Queues, Workflows, and Durable Objects that cannot be evicted, all with a kept worker. Module state in auxiliary Workers does not reset.
- Global values that a test or a mutant changes stay in a kept worker. The equivalence check had no such case.
- Vitest 5 and `@cloudflare/vitest-pool-workers` (0.13 to 0.23) were not run.
- Memory: over 2,500 runs, `workerd` grew from 138 MB to about 212 MB, and most of the growth was in the first 1,000 runs. Run time did not grow with the run count.

## Run it again

```sh
cd spikes/cloudflare-pool/fixture
pnpm install --ignore-workspace
pnpm test
node scripts/channels.ts
```

| Script | Question |
|---|---|
| `channels.ts` | 1 |
| `payload.ts` | 2 |
| `reload.ts [spec file]` | 3 |
| `cost.ts [runs] [label filter]`, `phases.ts`, `soak.ts` | 4 |
| `instrumented.ts`, `equivalence.ts`, `hang.ts`, `seed.ts` | 5 and the traps |
| `clock.ts` | 6 |
| `selection.ts` | 7 |

For question 8, add `@stryker-mutator/core` and `@stryker-mutator/vitest-runner` 10.2.0 to a copy of the fixture. Set `testRunner` to `vitest`, `concurrency` to 1, and `mutate` to the 4 pure modules.
