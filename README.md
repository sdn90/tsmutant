# tsmutant

Fast mutation testing for TypeScript projects that test with Vitest 4 or Vitest 5 (stock loop). tsmutant is 16 to 106 times as fast as StrykerJS on a library of pure functions, and 1.6 times as fast on a React web app.

The speed comes from how each mutant is run: worker processes that stay alive, step limits in place of timeouts, a virtual clock that skips timer waits, and a result cache. The core is Rust on [oxc](https://oxc.rs), and the tests run in Node worker processes.

A mutation tester introduces small changes into your source code one at a time and runs your test suite against each change. Each change is a mutant. When a mutant survives without causing a test failure, it points to behavior your tests do not check. tsmutant supports projects that use `vi.mock`, setup files, DOM environments, Vite plugins, or the Cloudflare Workers pool by running compatible test files in its own fast runner and falling back to the project's vitest for everything else.

tsmutant is at version 0.1.0 and is not on crates.io or npm. So far it has been measured on 2 projects on macOS: [es-toolkit](https://github.com/toss/es-toolkit), a library of pure functions, and [OpenHands](https://github.com/OpenHands/OpenHands), a React web app.

## Performance

Against StrykerJS 10.2.0, tsmutant runs 16 to 106 times as fast on es-toolkit and 1.6 times as fast on OpenHands.

| Project | Mutated files | Mutants | Workers | tsmutant | StrykerJS 10.2.0 | Ratio |
|---|---|---|---|---|---|---|
| es-toolkit | `src/array` | 750 | 4 | 1.06 s (0.95 to 1.13, 5 runs) | 112 s (110 to 114, 5 runs) | 106 |
| es-toolkit | `src/array` without 3 files | 649 | 4 | 0.91 s (0.88 to 0.93, 3 runs) | 31.6 s (31.3 to 31.9, 3 runs) | 35 |
| es-toolkit | All of `src`, `--run-loop fast` | 12,730 | 11 | 40.7 s (40.1 to 41.4, 6 runs) | 733 s (1 run) | 18 |
| es-toolkit | All of `src`, default settings | 12,730 | 11 | 44.9 s (44.5 to 45.6, 5 runs) | 733 s (1 run) | 16 |
| es-toolkit | All of `src`, second run with the cache | 12,730 | 11 | 24.1 s (24.1 to 24.2, 3 runs) | not measured | |
| OpenHands | 3 folders of `src`, 64 files | 2,699 | 8 | 1,992 s and 2,058 s (2 runs) | 3,195 s and 3,257 s (2 runs) | 1.6 |

Both tools ran on the same copy of each project with the same number of workers. Each figure is wall-clock time for the full process, startup included, and any figure with a range is the median.

The wide gap between the two projects comes down to how tsmutant executes test files. It picks between two execution paths, called run loops, for each test file. The fast run loop uses tsmutant's own module loader, test runner, and virtual clock. All es-toolkit test files except 3 use it, which removes most of the startup, module-loading, and timeout overhead that dominates the StrykerJS run on this library. Within es-toolkit, the ratio peaks at 106 when mutants create infinite loops that force StrykerJS to wait out timeouts and restart its runner, and drops to 16 on the full suite where real-clock busy-waits in `debounce.spec.ts` and `throttle.spec.ts` take about half of tsmutant's processor time.

The stock run loop runs the project's own vitest, keeping its config, plugins, setup files, and DOM intact. tsmutant keeps the vitest worker process alive between runs, but each test file still costs whatever vitest, jsdom, React, and real timers cost. Every OpenHands test file takes this path because the project has a setup file, so most of the runtime sits inside the tests themselves and in top-level setup mutants that every test file executes.

Read these numbers with their limits in mind. They come from 2 projects on a single macOS machine that was not idle during testing, with small run counts (1 run for StrykerJS on all of es-toolkit `src`, and 2 runs of each tool on OpenHands). The OpenHands benchmark covers a 64-file subset of its 1,071 source files, not the full repository. Full processor times, methodology limits, verdict-by-verdict comparisons against StrykerJS, and reproduction commands are in [benchmarks/README.md](benchmarks/README.md).

## Install

You need a Rust toolchain (1.99.1 or newer) and Node 22.18 or newer on your `PATH`. The project you want to test must have Vitest 4 or Vitest 5 in `node_modules`.

Install from a local checkout:

```sh
cargo install --path .
```

Prebuilt macOS and Linux binaries plus a thin `npx tsmutant` wrapper are configured in [npm/](npm/) and [.github/workflows/release.yml](.github/workflows/release.yml) for tagged releases.

## Quick start

Run tsmutant against a TypeScript project:

```sh
tsmutant run path/to/project
```

Common workflows:

```sh
# AI agent inner loop: test uncommitted changes with compact survivor output
tsmutant run . --diff HEAD --format compact

# Re-check specific surviving mutants after adding tests
tsmutant run . --mutants 12,57 --format compact

# CI pull request gate with GitHub Actions inline annotations (exits 2 below threshold)
tsmutant run . --diff origin/main --format github --min-score 80
```

Project defaults can live in `tsmutant.json` or the `"tsmutant"` field of `package.json`. See [docs/ci-and-agents.md](docs/ci-and-agents.md) for a copy-paste GitHub Actions workflow, `tsmutant.json` schema, and an `AGENTS.md` snippet.

tsmutant writes a full JSON report to `mutation-report.json` in the [mutation-testing-report-schema](https://github.com/stryker-mutator/mutation-testing-elements/tree/master/packages/report-schema) format alongside stdout.

## Usage

### Options

| Option | Effect |
|---|---|
| `--mutate <GLOB>` | Source files to mutate. Defaults to `src/**`. Can be repeated. |
| `--jobs <N>` | Number of worker slots (lanes) doing processor work. Defaults to the number of cores. Both run loops share the lanes, and each lane runs one test file at a time. |
| `--run-loop <auto\|fast\|stock>` | Selects which run loop runs each test file. `fast` uses tsmutant's own runner (Vitest 4). `stock` uses the project's Vitest (Vitest 4 and 5), which supports most features `fast` does not. `auto` (the default) uses `fast` for each file it supports and `stock` for the others. |
| `--load-mutants <run\|ignore>` | `run` (default) tests mutants observed during module load and setup. `ignore` skips them for faster runs at the cost of skipping load-time mutations. |
| `--evidence <whole\|reaching>` | `whole` (default) runs the full test file after covering tests pass to preserve strict oracle parity. `reaching` runs only tests that reached the mutant. |
| `--diff <REVISION>` | Test only mutants in lines that differ from the given git revision, new files included. |
| `--mutants <NUMBERS>` | Test only the mutants with these comma-separated IDs (intersects with `--diff` if both are set). |
| `--format <summary\|compact\|json\|markdown\|github>` | Output format on stdout. Defaults to `summary`. Use `compact` or `json` for AI agents, `github` or `markdown` for CI. |
| `--min-score <PERCENT>` | Exit with code 2 if the mutation score is below this percentage (`0` to `100`). |
| `--fail-on-survivors` | Exit with code 2 if any mutant survives or has no coverage. |
| `--report <FILE>` | Path for the JSON report. Defaults to `mutation-report.json`. |
| `--trace <FILE>` | Also write one JSON line per test-file run with its duration and result. |
| `--cache <DIR>` | Cache directory. Defaults to `node_modules/.cache/tsmutant` in the project. |
| `--no-cache` | Re-run every test and do not store results in the cache. |

### Verdict statuses

When a test executes the code of a mutant during the baseline run, that test is said to reach the mutant. Every mutant receives one of 5 statuses in the report:

| Status | Meaning |
|---|---|
| `Killed` | A test fails with the mutant active. |
| `Timeout` | A run with the mutant passes its step limit or timer limit, or makes no progress. |
| `Survived` | At least one test reaches the mutant, and every test passes. |
| `NoCoverage` | No test reaches the mutant. |
| `Ignored` | No verdict. Either a test file tsmutant cannot run or a test that fails with no mutant can reach the mutant, and no other test detects it. |

### Mutation operators

tsmutant implements 18 mutation operators based on the default operators of StrykerJS, with 2 differences. Arrow function mutants keep their parameters, producing `(a, b) => undefined`, and code inside a type cast (`x as T`) is mutated.

## Supported features and limits

When tsmutant cannot run a project or a test file, it reports the reason instead of guessing a verdict.

tsmutant supports Vitest 4 (fast and stock loops) and Vitest 5 (stock loop) on Node. Jest, vitest browser mode, Yarn PnP, and any `globalSetup` file that reaches a mutant are not supported. See [docs/ci-and-agents.md](docs/ci-and-agents.md) for `tsmutant.json`, GitHub Actions, `npx`, and AI agent workflows.

Some vitest features automatically send test files to the stock run loop, where each run takes longer. The summary explains why, and `config.testFileLoops` in the JSON report records which run loop ran each file:

- Features in a test file or its imports that send that file to stock vitest: `vi.mock`, `vi.hoisted`, `test.extend`, `retry`, a DOM environment (`happy-dom` or `jsdom`), a `.cjs` project module, or a test that fails only in the fast run loop.
- Features in the vitest config that send all test files to stock vitest: `setupFiles`, `globalSetup`, `globals`, `runner`, `retry`, `define`, `projects`, `includeSource`, `tags`, `testNamePattern`, `sequence.shuffle`, parallel hooks, custom snapshot settings, Vite plugins, `alias` and other `resolve` settings, `esbuild`, and `oxc`.

Projects using the Cloudflare Workers pool (`@cloudflare/vitest-plugin`) run in stock vitest. Each run starts a fresh `workerd` instance, which takes about 0.2 s, so local KV, D1, and Durable Object state does not leak into the next mutant. Do not use remote bindings, because their data stays after a run. Test files that load project code in an auxiliary Worker are not supported.

Inert literal properties in top-level objects are tracked with observation carriers so mutants never read by a test file do not trigger runs. Top-level mutants that are actually observed during module load or setup still run by default; pass `--load-mutants ignore` to opt out. Mutants are not type-checked, so a mutant that does not compile is still executed as generated.

Non-deterministic tests can affect results. When a test fails in the baseline run with no mutant, tsmutant drops the verdict (`Ignored`) for every mutant that only its file can check, while a flaky test that fails 2 times in a row with a mutant active produces a false `Killed`. A test that fails only when the processor is busy, or that listens on a fixed port while 2 workers run it at the same time, can also cause a false `Killed`, so tsmutant runs such a failure a second time and counts it only if it repeats. Tests with random input can move a mutant between `Survived` and `NoCoverage` from run to run, and a test that reads its own source text with `fn.toString()` sees the instrumented code.

## Comparison with StrykerJS

### Why tsmutant is faster

Both tsmutant and StrykerJS compile all mutants into one program and activate one mutant at a time with a switch. Both also run only the tests that reach the active mutant and stop at the first failure.

Rust is only a small part of the speed difference. Parsing es-toolkit and writing all mutants takes 0.17 s out of the 40.7 s total run. Most of the speedup comes from how worker processes, infinite loops, caches, timers, and test order are handled.

In both run loops:

1. Worker processes stay alive. StrykerJS starts a new worker thread for each mutant and test file, importing and collecting the test file again (measured at about 83 ms per mutant with 1 worker on es-toolkit). tsmutant keeps its worker processes between runs. In the fast run loop, it reloads modules inside the existing process, finishing 1,064 runs on `src/array` in 0.82 s of total worker time. In the stock run loop, it keeps the vitest worker and restores its state between runs.
2. Step limits replace wall-clock timeouts. A baseline run counts the loop steps of each test, and a mutant run stops if it passes 10 times the baseline steps plus 20,000. No run sits waiting for a timeout of several seconds.
3. Results are cached by content. Each cache key hashes the content of the modules, pure setup files, the test file, the settings, and the installed packages. A second run repeats only the runs whose key changed, plus the runs of test files (or setup files) whose results are not repeatable or reach outside the process, such as reading the file system or waiting on the real clock.

In the fast run loop only:

4. A virtual clock skips timer waits. When a timer is the only pending work, the clock jumps straight to it, so a test that sleeps 500 ms with `setTimeout` takes no real time. A mutant run also stops if it passes 5 times the timers of the baseline run plus 20.

In the stock run loop only:

5. The most probable test file runs first. tsmutant ranks the test files that reach a mutant by file name and by their share of reach in the source file. On a sample of 455 killed mutants, this order needed 628 test-file runs compared to 5,741 before ranking.
6. Observation carriers and POSIX `fork()` snapshots reduce redundant work. Unobserved literal mutants are pruned before running, and eligible test files load Vitest, `jsdom`, and setup once before forking isolated child processes per mutant.

### What StrykerJS does that tsmutant does not

- Supports test runners other than Vitest: Jest, Mocha, Jasmine, Karma, and others.
- Supports Vitest browser mode and a `globalSetup` file that reaches a mutant.
- Provides a type check for each mutant, an HTML report, a dashboard, and many configuration settings.
- Has years of use on many projects.

## Correctness

tsmutant makes 2 claims about each verdict when checked against stock vitest running on the plain mutated source. For a `Survived` mutant, stock vitest passes every test file. For a `Killed` or `Timeout` mutant, either stock vitest fails a test file, or the tests that reach the mutant fail when they run alone in file order.

To check those claims, `tsmutant oracle` applies mutants to plain source files and runs stock vitest directly as a ground-truth reference, and `tsmutant compare` checks a report against those oracle results.

| Project | Mutants that the oracle ran | Differences |
|---|---|---|
| es-toolkit, all of `src` | 2,747 | 1 |
| OpenHands, 10 source files | 1,166 | 0 |
| A Cloudflare Workers fixture | 66 | 0 |

The 1 difference is a mutant in `debounce.ts` that stock vitest itself fails in about 6 of 10 runs.

## Development

The integration tests require an installed copy of es-toolkit pointed to by `TSMUTANT_CORPUS`. Without it, they print `SKIPPED` and pass.

```sh
export TSMUTANT_CORPUS=/path/to/es-toolkit
cargo test
cargo clippy --all-targets -- -D warnings

cd harness
npm install
TSMUTANT_BINARY=../target/release/tsmutant npm run check
```

[docs/design.md](docs/design.md) explains the design, the layout of the code, the known limits, and the open items.

## License

tsmutant has the [MIT license](LICENSE). Some test fixtures come from other projects and have their own licenses. See [tests/fixtures/NOTICE.md](tests/fixtures/NOTICE.md).
