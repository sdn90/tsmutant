# Benchmarks

This document contains the full timing analysis, methodology limits, verdict-by-verdict comparisons, and reproduction commands behind the summary in [README.md](../README.md). All measurements compare tsmutant 0.1.0 with StrykerJS 10.2.0 on [es-toolkit](https://github.com/toss/es-toolkit) and [OpenHands](https://github.com/OpenHands/OpenHands). tsmutant 0.1.0 predates `--load-mutants ignore`, runtime-observed caching, `OwnedForkPool`, and per-test `fork()` snapshots.

## Timing results

| Project | Mutated files | Mutants | Workers | tsmutant | StrykerJS 10.2.0 | Ratio |
|---|---|---|---|---|---|---|
| es-toolkit | `src/array` | 750 | 4 | 1.06 s (0.95 to 1.13, 5 runs) | 112 s (110 to 114, 5 runs) | 106 |
| es-toolkit | `src/array` without 3 files | 649 | 4 | 0.91 s (0.88 to 0.93, 3 runs) | 31.6 s (31.3 to 31.9, 3 runs) | 35 |
| es-toolkit | All of `src`, `--run-loop fast` | 12,730 | 11 | 40.7 s (40.1 to 41.4, 6 runs) | 733 s (1 run) | 18 |
| es-toolkit | All of `src`, default settings | 12,730 | 11 | 44.9 s (44.5 to 45.6, 5 runs) | 733 s (1 run) | 16 |
| es-toolkit | All of `src`, second run with the cache | 12,730 | 11 | 24.1 s (24.1 to 24.2, 3 runs) | not measured | |
| OpenHands | 3 folders of `src`, 64 files | 2,699 | 8 | 1,992 s and 2,058 s (2 runs) | 3,195 s and 3,257 s (2 runs) | 1.6 |

Both tools ran on the same copy of each project with the same number of workers. Each figure is wall-clock time for the complete process, startup included, and any value with a range is the median.

### es-toolkit: most of the time was overhead

tsmutant selects between two execution paths, called run loops, for each test file: its own fast run loop (with a custom module loader, test runner, and virtual clock) or the stock run loop (the project's own vitest). Almost every test file in es-toolkit uses the fast run loop, so the speedup ratio depends on what dominates each subset.

Mutants that loop forever produce the largest ratio. When a mutant enters an infinite loop, StrykerJS waits for a timeout and then restarts its test runner. tsmutant counts loop steps against the baseline and stops once the mutant passes its step limit. The 3 files removed in the second row (`combinations.ts`, `windowed.ts`, and `zipObject.ts`) contain the mutants that cost StrykerJS the most time, and excluding them drops the `src/array` ratio from 106 to 35.

Tests that wait on the real clock produce the smallest ratio. Across all of `src`, `debounce.spec.ts` and `throttle.spec.ts` call a function in a loop until real time passes. tsmutant's virtual clock cannot shorten busy-waits on wall time, and those 2 files use about half of its processor time.

Processor time shows the same gap as wall time. On `src/array`, tsmutant uses 4.2 s and StrykerJS uses 495 s. On all of `src`, tsmutant uses 410 s and StrykerJS uses 6,086 s.

Except for the default-settings row, the es-toolkit rows in the table ran with `--run-loop fast`. The default, `--run-loop auto`, also runs 3 test files in stock vitest and gives a verdict to 110 more mutants. Both settings were measured again at tsmutant 0.1.0, 5 runs each in turn: all of `src` takes 40.4 s (40.3 to 40.7) with `fast`, and `src/array` takes 0.95 s with both.

### OpenHands: most of the time is the tests

The OpenHands benchmark mutates 3 folders (`src/components/shared`, `src/stores`, and `src/services`) covering 64 source files. The project has 4,240 tests across 539 files and uses jsdom, a setup file, Vite plugins, and `vi.mock` in 250 files. At 0.1.0, the setup file sent all OpenHands test files to tsmutant's stock run loop.

tsmutant made about 30,000 test-file runs in each benchmark, averaging 0.5 s per run (0.2 s to load modules and 0.3 s to execute tests). jsdom, React, and real waits in the tests take most of that time, and tsmutant does not shorten them. Total processor time is about 15,200 s per run for tsmutant and about 24,500 s for StrykerJS.

Static mutants (mutants in top-level code evaluated at import or setup time, so every test file executes them) cost the most in both tools. OpenHands's setup file loads `src/services/settings.ts`, making its 28 top-level mutants active in all 537 test files that run. Any surviving static mutant requires running every test file against it. StrykerJS counts 380 such mutants in the subset and estimates that they take 95 % of its time. StrykerJS can skip them with `ignoreStatic`. At 0.1.0, tsmutant had no equivalent option (added later as `--load-mutants ignore`), so both tools ran them here.

## Limits of this comparison

All runs took place on one machine: an Apple M4 Pro with 8 performance cores and 4 efficiency cores, running macOS 27.2.1, Node 26.13.1, and vitest 4.1.10. The machine was not idle during testing. On es-toolkit, the 1-minute load average before a run was 4 to 34, and the runs of the two tools alternated. On OpenHands, the 1-minute load average was 4 to 24, and the tools ran one after the other.

Sample sizes and coverage are small. The StrykerJS measurement on all of es-toolkit `src` is a single 12-minute run. The OpenHands row consists of 2 runs per tool, each taking 33 to 55 minutes, over 64 of the project's 1,071 source files, and neither tool ran all of `src`.

StrykerJS ran with its default settings in the main table. Two non-default StrykerJS settings were also measured on es-toolkit only: `timeoutMS: 1000` on `src/array` reduced its time from 112 s to 92 s (2 runs), and `ignoreStatic: true` on all of `src` reduced its time from 733 s to 493 s (1 run) while skipping 943 mutants. StrykerJS's incremental mode was not measured, so the cache row has no StrykerJS value.

The two tools also generate slightly different mutant counts. StrykerJS creates 748 mutants in es-toolkit `src/array`, 12,653 in all of es-toolkit `src`, and 2,684 in the OpenHands subset, compared to 750, 12,730, and 2,699 for tsmutant.

Finally, one OpenHands test (`DeleteProfileModal`) fails intermittently even with no mutant active. StrykerJS stops whenever a test fails in its initial test run, which occurred in 1 of its 3 starts after 113 s, and the table does not count that failed start. tsmutant continues and leaves mutants that only that test file can check without a verdict.

## Verdict comparison

Two mutants are counted as identical when their file, location, operator, and replacement text match. In the tables below, `Killed`, `Timeout`, and `RuntimeError` are grouped into a single category: `Detected`. Where discrepancies were checked against stock vitest on plain mutated source, that check was run with `tsmutant oracle` (a ground-truth runner that applies each mutant directly without instrumentation).

### es-toolkit

In `src/array`, 735 mutants are identical between the two tools, and both tools give the same verdict for all 735.

In all of `src`, 12,405 mutants are identical:

| tsmutant | StrykerJS | Mutants |
|---|---|---|
| Detected | Detected | 10,735 |
| Survived | Survived | 1,358 |
| NoCoverage | NoCoverage | 29 |
| Survived | NoCoverage | 58 |
| Detected | Survived | 116 |
| No verdict | Survived, NoCoverage, or Detected | 109 |

All 116 mutants detected only by tsmutant fail in stock vitest on plain mutated source when checked with `tsmutant oracle`. Of those 116, 106 are in `src/compat/_internal/baseIsEqualWith.ts`, and the reason StrykerJS reports them as survived is not known. Among mutants that received a verdict in tsmutant, no mutant was detected only by StrykerJS.

The 109 mutants with no verdict appear because this comparison used `--run-loop fast`. The fast run loop cannot run 2 test files that need a DOM, and 1 test fails in it with no mutant. StrykerJS detects 6 of those 109. Running with the default `--run-loop auto` sends those 3 files to stock vitest and gives every mutant a verdict. The remaining 58 differences are between `Survived` in one tool and `NoCoverage` in the other, both of which mean no test detected the mutant.

### OpenHands

In the 64-file OpenHands subset, 2,396 mutants are identical:

| tsmutant | StrykerJS | Mutants |
|---|---|---|
| Detected | Detected | 1,098 |
| Survived | Survived | 648 |
| NoCoverage | NoCoverage | 359 |
| Survived | NoCoverage | 169 |
| Survived | Detected | 33 |
| Detected | Survived | 2 |
| No verdict | Survived, NoCoverage, or Detected | 87 |

The 33 mutants detected only by StrykerJS are false kills. StrykerJS runs only the tests that execute (reach) the mutant. For these 33 mutants, that selection is 1 test from a file, and that test fails when run alone with no mutant active. Stock vitest passes each whole test file with the mutant. tsmutant avoids those false kills by running each test selection with no mutant first and falling back to the whole file when the selection fails.

The 2 mutants detected only by tsmutant are real kills. Each mutant leaves an event listener attached, which breaks later tests, and stock vitest exits with code 1 and 12 unhandled errors. StrykerJS does not run those later tests because they do not reach the mutant.

The 87 mutants with no verdict are reached by the file containing `DeleteProfileModal`, which failed with no mutant in this run. StrykerJS detects 6 of them, and the test that fails is `DeleteProfileModal` itself. Another 169 mutants are `Survived` in tsmutant and `NoCoverage` in StrykerJS, both indicating that no test detected the mutant.

Some verdicts also change between the 2 runs of each tool. StrykerJS changed 9 of its 2,684 verdicts, with 8 of those in `settings.ts`. tsmutant changed 30 of its 2,699 verdicts: 28 moved between `Survived` and `NoCoverage`, and 2 became `Killed` in the second run. Those 2 were false kills caused by a test listening on a fixed port when 2 workers ran it at the same time, so tsmutant now runs such a failure a second time.

The table above compares the first run of tsmutant against the second run of StrykerJS. `tsmutant oracle` judged the 33 false kills and 2 real kills on an earlier pair of runs covering the same mutants. In that earlier pair, tsmutant also had 2 false kills: one came from a test that reads the output of a child process (such failures now run a second time), and the other came from a test that failed 2 times in a row under load.

## Reproducing the benchmarks

### es-toolkit

Check out es-toolkit at commit `e37c4e76`, set `nodeLinker: node-modules` in `.yarnrc.yml`, and add `**/node_modules/**` and `**/.stryker-tmp/**` to `test.exclude` in `vitest.config.mts`.

Run the timing commands:

```sh
/usr/bin/time -p tsmutant run . --mutate 'src/array/*.ts' --jobs 4 --no-cache --run-loop fast
/usr/bin/time -p tsmutant run . --jobs 11 --no-cache --run-loop fast
/usr/bin/time -p tsmutant run . --jobs 11 --no-cache

CONC=4 MUTATE='src/array/*.ts,!src/array/*.spec.ts' /usr/bin/time -p npx stryker run stryker.config.mjs
CONC=11 MUTATE='src/**/*.ts,!src/**/*.spec.ts' /usr/bin/time -p npx stryker run stryker.config.mjs
```

`stryker.config.mjs`:

```js
export default {
	testRunner: 'vitest',
	reporters: ['json'],
	concurrency: Number(process.env.CONC),
	mutate: process.env.MUTATE.split(','),
	cleanTempDir: 'always',
};
```

### OpenHands

Check out OpenHands at commit `2136d7a7`. See [docs/corpora/openhands.md](../docs/corpora/openhands.md) for install steps and [openhands-stryker-setup.md](openhands-stryker-setup.md) for the StrykerJS config. The script [openhands-bench.sh](openhands-bench.sh) runs both tools and writes their reports to `benchmarks/out/`, and [verdicts.mjs](verdicts.mjs) counts the verdict pairs of 2 reports.

The command for tsmutant is:

```sh
export NODE_OPTIONS=--no-experimental-webstorage
/usr/bin/time -p tsmutant run . --jobs 8 --no-cache \
	--mutate 'src/components/shared/**' --mutate 'src/stores/**' --mutate 'src/services/**'
```
