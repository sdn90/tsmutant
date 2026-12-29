# Design

This document explains how tsmutant works and why it has this shape. It is for an engineer who wants to change the code or to judge the verdicts. For use and options, see the [README](../README.md). For measurements, see [benchmarks/README.md](../benchmarks/README.md). The write-ups in [spikes/](../spikes/README.md) hold the experiments behind the main choices.

## The problem

A mutation tester changes the source in one place, runs the tests, and records whether a test fails. A real project has thousands of such changes. es-toolkit has 12,730 mutants, so any cost that repeats for each mutant decides the total time.

Most of that repeated cost is not test code. On `src/array` of es-toolkit, StrykerJS spends a median of 64 ms for each normal mutant, because each pair of a mutant and a test file gets a new worker thread, a new import and a new collection. The processor time that the tests themselves need is about 25 µs for each pair. The other large cost is waiting. In that folder, 3 source files with runaway mutants cause 83 % of the StrykerJS mutation phase, and about 97 % of the time in the test bodies is sleep on timers.

The goal is to pay only for the tests that a correct verdict needs. A verdict must also agree with stock vitest on the plain mutated source. Speed that changes a verdict has no value, so each shortcut in this document has a condition that makes it safe, and a fallback when the condition does not hold.

## The model

### One program with all mutants

tsmutant puts all mutants into one instrumented program and selects one of them at run time. This technique has the name mutant schemata. A mutated expression becomes a ternary on a number:

```js
__tsmutant.active === 7 ? a - b : a + b
```

The value 0 means that no mutant is active. The program is built one time, and a change of the mutant is a change of one field.

The rewrite works on the syntax tree and not on the text. A replaced operator token can give another tree: `a || b || c` with the second `||` changed to `&&` in the text is `a || (b && c)`, not `(a || b) && c`. The ternary fits each position that holds a value. Positions that hold a reference, such as the operand of `delete` or the callee in `a.b()`, get the switch on the full surrounding expression. Statement mutants use other forms, for example an early return for a removed function body. Some positions never hold a switch, because any switch there changes the meaning of the program. Examples are directives, module specifiers, types and enum members.

The fast run loop (`src/modules/build.rs`) writes 2 builds of each module from one table of mutation sites:

- The **baseline build** has record helpers in place of the ternaries. It records which mutants a test reaches, and whether the value of the mutant is different from the original value.
- The **mutant build** has the ternaries.

The stock run loop (`src/modules/instrumented_source.rs`) uses `unified_build` to write one 3-mode build of each module (`__tsmutant.record ? helper : ternary`, with leaf shortcuts and `evalBinary` or `evalTruth` for nested sites). Vitest opens once for each lane and switches between baseline, single-mutant, batched, and `visit` runs without rebuilding or restarting Vite.

Both builds also count loop steps. The tests of the mutator fold the mutant build back for each mutant, and compare the result with an independent text mutant.

### Reach and the baseline

Before any mutant runs, tsmutant runs each test file 2 times in baseline mode (the baseline build in the fast loop, or the unified build with recording enabled in the stock loop). This gives the reach of each test: the set of mutants whose code the test evaluates. Code that runs during load, collection, `beforeAll` or `afterAll` belongs to the whole file, not to one test.

If no run of a file evaluates a mutant, the file cannot detect it. The same is true if the mutant is evaluated but its value never differs, as long as the replaced expression has no side effects. tsmutant uses this second filter only for numbers, strings and booleans. All other values count as different.

These filters need a repeatable baseline, which tsmutant checks for each test rather than only for the whole file. If both baseline runs share the same test structure (`has_same_structure_as`) and only some tests differ in reach or step counts, deterministic sibling tests keep subset coverage alongside the unrepeatable tests (`[deterministic..., unrepeatable...]`). Imported mutants without repeatable reach fall back to the unrepeatable tests. If the file structure or file-level reach differs, the whole file falls back to its import closure. Files with any unrepeatable test do not batch or cache. A test that fails in both runs is a known failure. Its file stays in use and only the results of that test are ignored. A file that fails in only 1 of the 2 runs is excluded, because the same failure in a mutant run would look like a detection.

Mutants observed during module load and setup run by default (`--load-mutants run`). Pass `--load-mutants ignore` to skip them.

### The unit of evidence

The evidence for a verdict is a set of runs. One run is `(mutant, test file, selection)`. The mutant is active before the file loads, so mutants in top-level code need no special case. Each run isolates module state, either by reloading modules or, in stock visit runs, by forking a clean copy-on-write snapshot before the first test that reaches the mutant (load-time mutants always run with the mutant active before load). The selected tests run in file order with the concurrency that the file asks for. The run stops at the first failure.

There are 2 selections:

- **Covering**: the tests of the file that reach the mutant.
- **Whole**: all tests of the file.

The covering tests run first, because they are few and usually find the mutant. With `--evidence whole` (the default), if they pass, the whole file runs too. A test that does not reach the mutant can still see state that another test left behind, so a passing selection does not prove that the file passes. With `--evidence reaching`, tsmutant stops after the covering tests pass.

When a file takes 1,000 or more baseline steps and a covering subset already takes at least half of them (`subset.steps * 2 >= whole.steps`), tsmutant skips the subset step and runs the whole file directly.

A selection can also fail for a reason that is not the mutant, for example because its tests depend on a test outside the selection. The first time a selection detects a mutant, tsmutant runs the same selection with no mutant. If that run fails, the selection gives no evidence and the whole file decides.

### Verdicts

The verdict is a pure function of the stored evidence. It lives in `src/verdict.rs` and does not know how a run was made.

| Verdict | Condition | Claim |
|---|---|---|
| `Killed` | One run fails | Stock vitest fails a test file with this mutant, or the covering tests of a file fail when they run alone in file order |
| `Timeout` | No run fails, and one run goes over a limit or makes no progress | The same claim as `Killed` |
| `Survived` | All required runs pass, or no value ever differs | Stock vitest passes each test file with this mutant |
| `NoCoverage` | No test reaches the mutant | The same claim as `Survived` |
| `Ignored` | The result would be `Survived` or `NoCoverage`, but an incomplete test file can reach the mutant | None |

A test file is incomplete if it is excluded or if it has a known failure. `Ignored` replaces only the 2 verdicts that claim that nothing detects the mutant. A detection by another file stays valid.

One detection is enough for `Killed` or `Timeout`, so the work on a mutant stops there. `Survived` needs each required run. There is no safe way to skip one, because a failure in any of them changes the verdict.

The runs of one mutant follow a fixed order, one after the other, even when grouped into stock visit or batch runs across workers. The report therefore does not depend on which worker is faster.

## The 2 run loops

A run loop is the part that loads modules, runs setup, runs the tests and resets the state. tsmutant has 2 of them, because no single one is both fast and complete.

The **fast run loop** is a part of tsmutant. It loads modules from memory with its own loader, and uses the `@vitest/*` packages of the project for the test API. It supports Vitest 4, Vitest 5, and `vite-plus/test`, plus local JS or TS `setupFiles`, string `resolve.alias` and `test.alias`, `define` and `defines`, and CommonJS globals (`require`, `module`, `exports`, and `import.meta.vitest`). A new instance of the project modules costs a median of 30 µs for a test file of es-toolkit. After each run the worker compares global values with their first state. If a run left something that a reload does not repair, the process is replaced. The fast loop is frozen for pure Node unit tests, and Vitest 5 falls back to stock if its layout lacks `dist/browser.js` or `dist/runtime.js`.

The **stock run loop** drives the project's Vitest (Vitest 4, Vitest 5, or `vite-plus`) through its Node API. It opens one `StockInstance` for each lane against the single 3-mode build. A Vite plugin gives the instrumented source to the project's pipeline, so aliases, plugins, `vi.mock`, setup files, and DOM environments work as they do without tsmutant. A check confirms that each project module went through the plugin. Without it, a module that Vite bundled earlier would run with no mutants and no error.

- **Owned `fork()` worker pool (`OwnedForkPool`).** On macOS and Linux, for Vitest's `forks` pool, tsmutant replaces the pool with a template process (`harness/stock/pool/fork-pool.ts` and `fork-worker.ts`) that preloads `vitest/worker` once and calls OS `fork()` over private Unix `socketpair` channels (`FramedChannel`) for each run. Each run gets fresh OS-isolated memory through copy-on-write without resetting globals or intercepting private Vitest pool internals.
- **Per-test `fork()` snapshots (`visit`).** For repeatable files without load-time mutant reach, one run child loads the file once and forks trial children in `beforeAll` or in `beforeEach` right before the first test that reaches each mutant (`startBefore`). Each boundary runs a null-branch (`active = 0`) control before accepting a non-passing result. Trial children relay read-only Vite RPC calls (`fetch`, `resolve`, `transform`, `resolveSnapshotPath`, and `getSourceMap`) through the parent and capture unhandled errors. Unusable boundaries (active handles, crashes, non-stack hook sequencing, or failed control) fall back to separate runs.
- **Multi-project workspaces (`test.projects`).** Each `(test file, project, pool, environment, configDigest)` tuple is tracked as an independent `SpecIdentity`. Each spec routes to its single Vitest project, unlocking `visit` snapshots, batched runs, and per-project caching. Shared file paths are labeled `path [project]` in reports.
- **Other pools.** `threads`, `vmThreads`, `vmForks`, and Cloudflare Workers run through the project's pool. Cloudflare Workers always uses a fresh `workerd` process for each run.

### How a test file is routed

With `--run-loop auto`, a test file runs in the fast loop unless there is a reason that it cannot. There are 3 points where a file can go to the stock loop:

1. The Vitest config has a setting that the fast loop does not apply, such as `globalSetup`, third-party Vite plugins (beyond Vitest and allowlisted `vite-plus` plugins), `test.projects`, RegExp or `customResolver` aliases, unsupported `define` keys, or a setup file that is not a local JS or TS project script. All files go to stock Vitest, and no fast worker starts.
2. The test file, a setup file or one of their static imports needs a feature that the fast loop lacks, such as `vi.mock` or a DOM environment.
3. The fast baseline refuses the file, or one of its tests fails there with no mutant.

The route is a property of the file, not of the mutant. A mutant that files of both loops reach gets evidence from both, and the verdict function joins it. The report records the loop of each file and the reason in `config.testFileLoops`.

### The order of runs

For one mutant, fast files run before stock files, because a fast run costs less and a detection ends the work. Fast files are ordered by their baseline timers, then by the number of mutants that they reach, then by their steps.

Stock runs are expensive, so the order matters more there. The file that is most about the mutated source runs first. The rank uses the words that the 2 file names share, and then the share of the mutants reached by the test file that are in this source file. On a sample of 455 killed mutants of OpenHands, this order needed 628 runs, compared to 5,741 with the earlier order. The floor is 455. In the stock loop, `WorkUnit::Visit` groups eligible covering and promoted whole-file mutants for the same file into multi-trial snapshot runs inside the main scheduling loop.

Both loops share the lanes of `--jobs`. A sleeping test does not use a processor core, so up to 2 more lanes for each job take the mutants whose tests mostly wait.

## Limits on a run

A mutant can make a loop endless. A wall-clock timeout finds this slowly and depends on the load of the machine. tsmutant uses counts instead, and takes the budget of each run from the baseline of the same tests.

| Limit | Budget | Purpose |
|---|---|---|
| Steps | 10 times the baseline steps, plus 20,000 | Stops an endless loop in project code |
| Timers | 5 times the baseline timers, plus 20 | Stops code that starts timers without end. Fast loop only |
| Wall clock | 5 times the baseline time, plus 2 s | Stops a loop that no counter sees, for example inside a package |

Each loop iteration in project code counts as a step, and so does each read of the switch. When the counter passes its budget it throws. User code can catch that error, so the harness also records that the budget was passed. A test cannot pass after that. In the stock loop, the worker writes a signal to its error output, so the lane knows the reason even if it must stop the worker.

The step and timer budgets do not depend on the machine load. They are still a convention: a mutant that is correct but much slower than the original counts as `Timeout`.

## The virtual clock

In the fast loop, time moves forward when nothing else can happen. If timers are the only pending work, the clock moves to the earliest one, and a test that sleeps for 500 ms takes no real time. All timers that are due at that moment fire in the order that Node gives them.

If a file, a socket, a child process, a thread or another native operation is pending, the clock does not move, and the timer fires at its real time. If nothing at all is pending, the run cannot continue. It ends with no progress and counts as a detection.

The clock is in place before vitest loads. Test deadlines, `vi.waitFor`, `expect.poll` and fake timers therefore all use the same time. `Date`, `performance.now` and `process.hrtime` follow it too. Some clock reads stay real, such as `Event.timeStamp` and the clocks in child processes.

The virtual clock has 2 visible effects:

- A loop that reads the clock until a time is reached uses real time. In es-toolkit, 2 test files do this and use about half of the processor time of a full run.
- A skipped wait is never late. In Node a timer is usually 1 to 2 ms late. A mutant that stock vitest detects only through that delay survives here. The known example is `debounce.ts:205` in es-toolkit, which stock vitest itself fails in about 6 of 10 runs.

The stock loop has the real clock, because a virtual clock must load before Vitest and the stock loop runs the project's Vitest worker.

## Failures that depend on time

A busy machine can make a correct test fail. Such a failure must not become a kill.

During the baseline, tsmutant notes each test that reads a clock or starts a timer. In the stock loop it also notes a test that starts a child process or listens on a socket. These tests are time-sensitive. When a time-sensitive test fails with a mutant active, the same run starts one more time, and the second result is the result. A stop at the wall-clock limit gets a second run in every file. A failure that is not tied to a measured test gets one if any part of the file is time-sensitive.

All other failures count at once. The step and timer budgets also need no second run.

In one run on the OpenHands subset, 1,009 failures ran a second time and 9 did not repeat. The rule does not remove all false kills. A test that fails 2 times in a row by chance is still reported as `Killed`.

## The result cache

The cache holds evidence, not verdicts. Records use format `tsmutant results 2` with two-level keys `<base_key>-<observed_digest>`. Multi-project workspaces store records in per-spec buckets keyed by `(path, project, pool, environment, configDigest)`. Each record holds the baseline of the test file and the outcome of each run. A stored outcome goes through the same scheduler and the same verdict function as a new one, so a cached run gives the same report.

- **Base key.** A BLAKE3 hash of the tsmutant executable, the run loop, the resolved settings, runtime environment variables (`inputs::runtime_environment()` hashes `TZ`, `LANG`, `NODE_ENV`, `NODE_OPTIONS`, `VITEST`, `CI`, and `LC_*`, `NODE_*`, `UV_*`, `V8_*`, `SSL_*`, `VITEST_*`, and `VITE_*` prefixes, plus the other listed runtime variables), the Node version, the platform, the locale, the time zone, each `package.json` and lockfile visible from the project and imported packages, the test file, its spec identity, its snapshot file, the modules in its import closure, pure local `setupFiles` closures, and (for stock runs) non-module project files.
- **Observed key.** `harness/observe/inputs.ts` observes `process.env` reads (`envAll` on enumeration), `process.loadEnvFile`, `node:fs` and `node:fs/promises` reads (including absent outside-project `access`, `exists`, `lstat`, and `stat` probes), native addon loads (`process.dlopen`), `node:sqlite`, and external effects (`fetch`, `WebSocket`, `http`, `https`, `net`, `tls`, `dgram`, `dns`, `child_process`, and `worker_threads`). Per-package observations are scoped by package name via call stacks.

A mutant has a number inside its closure, not a global number. A change in a file outside the closure therefore keeps the record.

tsmutant stores nothing if it sees external I/O effects, modules Vitest loads outside the static graph, computed or unresolved imports, linked packages outside `node_modules`, missing lockfiles, `globalSetup` (scoped per project in multi-project workspaces), unreadable or non-project `setupFiles`, mid-run input changes (`ChangedDuringRun`), or pools where the observer cannot run (`vmThreads`, `vmForks`, and Cloudflare Workers). Failing or unrepeatable baselines, wall-clock stops, and time-sensitive failures are also not stored.

Each test file bucket keeps its 8 newest records. A run that stops before its end stores nothing.

`--diff` is a separate filter. It keeps the mutants whose lines differ from a git revision. The build still holds all mutants, so a partial run and a full run share records.

## The oracle and `compare`

The claims in the verdict table can be tested, and tsmutant has 2 commands for this.

`tsmutant oracle` is the ground truth. It copies the project, writes one mutant as plain source text, and starts stock vitest in a new process on all test files that can import the mutated module. It uses no instrumentation, no fork pool or snapshot reuse, and no virtual clock. It is slow: the median was 5.2 s for each mutant on es-toolkit.

`tsmutant compare` checks a run report against oracle reports. For `Survived` and `NoCoverage`, all files must pass. For `Killed` and `Timeout`, a file must fail. If all files pass, `compare` asks the oracle to run only the covering tests of the test file that made the detection. They must fail with the mutant and pass without it. `Ignored` makes no claim, so there is nothing to check.

| Project | Mutants that the oracle ran | Differences |
|---|---|---|
| es-toolkit, all of `src` | 2,747 | 1 |
| OpenHands, 10 source files | 1,166 | 0 |
| A Cloudflare Workers fixture | 66 | 0 |

The 1 difference is the `debounce.ts:205` mutant from the section on the virtual clock.

## Layout of the code

The Rust program finds, instruments, schedules and reports. The TypeScript harness runs tests in Node processes. The 2 sides exchange JSON lines over a local socket, and `harness/protocol.ts` defines the messages. The harness is embedded in the binary.

Modules in `src/`:

- `cli.rs` and `cli/`: the commands and their options
- `config.rs`: reads `tsmutant.json` and `"tsmutant"` in `package.json`
- `run/` and `run.rs`: the phases of `tsmutant run`, from settings to the report
- `modules/`: file discovery (unioning Vitest imports and `src/**`), import resolution, the module graph, fast-loop builds, and unified 3-mode stock source
- `mutants/`: mutation operators, site collection, instrumentation, and the step counter
- `suite/`: the names of test files and tests
- `baseline/`: reach, per-test repeatability, costs, the route of each file, and time-sensitive tests
- `schedule/`: run order, budgets, `visit` batches, second runs, and streaming JSONL trace
- `verdict.rs` and `verdict/`: the evidence store and the verdict function
- `workers/`: worker processes, lanes, settings, and the protocol
- `cache/`: two-level base and observed keys, setup-file closures, records, and refusals
- `changes/`: the lines that `--diff` selects
- `report/`: summary, compact, JSON, markdown, GitHub annotations, and score gates
- `oracle/`: plain mutants in stock Vitest
- `differential/`: the `compare` command

Folders in `harness/`:

- `settings/`: reads the Vitest config and names what the fast loop does not support
- `build/`: reads the manifest that the Rust side writes
- `modules/`: the fast-loop module loader, externals, and CommonJS globals
- `observe/`: runtime input observer (`inputs.ts`), package attribution, and carrier helpers
- `realm/`: the virtual clock, defines, pending work, and global-value checks
- `run/`: baseline and evidence runs in the fast loop
- `vitest/`: the test API of the fast loop, on top of the `@vitest/*` packages
- `stock/plugin/`: the Vite plugin that supplies unified instrumented source
- `stock/pool/`: `OwnedForkPool`, `fork-worker.ts`, `FramedChannel`, and pool selection
- `stock/run/`: `setup.ts`, per-test `fork()` snapshot runner (`visit.ts`), and stock run plans
- `stock/settings/`: per-project specs, `configDigest`, test files, setup files, and imports as Vitest sees them
- `stock/snapshot/`: native `fork()` and `socketpair` addon (`fork.ts`) and `TrialForkHost` bridge
- `dev/`: scripts that measure and compare parts of the harness
- `tests/`: harness tests and fixtures

## Known limits and open items

Some differences from stock vitest come from the method and stay:

- A test that reads source text, through `fn.toString()` or a `?raw` import, does not see the plain mutated source.
- The baseline decides which tests are time-sensitive. If only the mutant makes a test read a clock, its failure counts at once.
- TypeScript drops unused imports based on the original source, not on the mutated source.
- An import with a computed specifier is not in the static import closure.
- A test file with random input can have a different reach in each run, so a mutant can move between `Survived` and `NoCoverage`.

These items are open:

- **`tsmutant mutants` defaults to `src/**`.** Unlike `tsmutant run`, it does not yet use Vite-driven source discovery.
- **Stock base keys include non-module project files.** Editing a non-module file such as `README.md` invalidates stock cache entries, while edits to unimported modules stay scoped.
- **Non-`forks` pools do not use `OwnedForkPool` or runtime observation.** `vmThreads`, `vmForks`, and Cloudflare Workers refuse caching, and Cloudflare Workers pays for a fresh `workerd` process for each run (about 0.2 s).
- **Runtime observation limits.** `harness/observe/inputs.ts` does not trace native file reads inside third-party plugins, `util.inspect(process.env)`, or `$VAR` expansion inside `.env` files.
- **Benchmark platform coverage.** Benchmarks and real-repo profiling ran on macOS (Apple M4 Pro). Linux is covered by CI unit, wrapper, and harness tests.
