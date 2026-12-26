# StrykerJS baseline on es-toolkit

StrykerJS spends 97 s in the mutation phase for 748 mutants at concurrency 4.

- 83% of that phase comes from 3 files whose mutants run away: 12 wall-clock timeouts and 1 crash. Without those files the phase is 16.4 s.
- A normal mutant costs about 83 ms of overhead (median 64 ms), because each (mutant, spec file) pair starts a new worker thread and loads everything again.
- The floor is 2.0 s without stop at first kill, and 0.31 s if the killing test runs first.
- About 97% of the floor is `setTimeout` sleep. The CPU floor is 0.066 s.

## Setup

| Item | Value |
|---|---|
| Machine | Apple M4 Pro, 8 performance + 4 efficiency cores, Node v26.13.1 |
| Corpus | es-toolkit `e37c4e76296699ac43204c732acedf4cd23ad1ba`, copy in `repo/` |
| Versions | vitest 4.1.10, vite 7.3.6, `@stryker-mutator/core` and `vitest-runner` 10.2.0 (newest, works with vitest 4.1 without changes) |
| `mutate` | `src/array/*.ts,!src/array/*.spec.ts`: 70 files, 748 mutants, 1410 related tests in 214 spec files |
| "Clean" set | The same without `combinations.ts`, `windowed.ts`, `zipObject.ts`: 67 files, 647 mutants, 1363 tests |
| StrykerJS options | Defaults: `perTest` coverage, bail at first failure, `threads` pool, `related: true`, `ignoreStatic: false` |

Changes made in the copy only:

- `nodeLinker: node-modules` in `.yarnrc.yml`. The repository uses Yarn PnP. StrykerJS under PnP was not tried.
- `**/node_modules/**` and `**/.stryker-tmp/**` added to `test.exclude`. The repository replaces the vitest default excludes, so with a real `node_modules` it also ran the tests of its dependencies.

Load caveat: other spikes ran at the same time. The 1-minute load average was 8 to 13 during the concurrency 4 runs (this includes our own load) and 5 to 9 during the clean concurrency 1 run. `main-c4-4` had more load and is listed separately.

## Numbers

One sample is one complete process run, unless the row says otherwise.

| Quantity | Value | Samples and method |
|---|---|---|
| Stock `vitest run` | 5405 passed, 1 skipped, 0 failed, 719 files | 3 runs, same result. 711 spec files are in `src/`, 8 are elsewhere |
| Stock wall time | 15.4 s and 16.1 s; 35.0 s for the first run after install | 3 runs, default workers |
| Stock CPU time | 108 to 115 s | `time -l`, user + sys |
| `vitest run src/array/chunk.spec.ts`, new process | 0.40 s wall (0.40 to 0.42), 0.48 s CPU | 5 runs. Cost of the naive method for one mutant |
| Main run, concurrency 4, total wall | 114.1, 111.1, 114.8 s; 146.7 s under more load | 4 runs. 4 earlier runs without event data: 112.0, 114.5, 116.2, 118.3 s |
| Main run CPU | 497 to 523 s; 602 s under more load | Same 4 runs, user + sys |
| Phase: read and instrument | about 0.3 s, then 1.7 s to make the sandbox and 1.5 s to start the runners | 1 run, log time stamps (`main-c4-4`). Clean runs: 0.1, 0.6 to 0.8, 0.8 to 0.9 s |
| Phase: dry run | 13.7, 12.6, 12.9 s; 18.7 s under more load | Reported by StrykerJS. Test bodies are only 1.1 s of it |
| Phase: mutation | 97.2, 95.1, 98.6 s; 122.9 s under more load | Plan ready to last mutant result |
| Mutants by status (`main-c4-1`) | Killed 643, Survived 44, Timeout 56, NoCoverage 4, RuntimeError 1 | JSON report |
| Mutation phase, clean set, concurrency 4 | 16.6, 16.4, 16.1 s | 3 runs |
| Mutation phase, clean set, concurrency 1 | 60.5 s | 1 run |
| Mutation phase, all 748, concurrency 1 | 363.8 s | 1 run |
| Subset of 197 mutants, concurrency 1 | 17.7, 17.5 s mutation phase; 90, 89 ms per mutant | 2 runs, globs in `out/c1-subset.globs` |

### Overhead per mutant, `o_s`

| Set | wall × concurrency ÷ executed | Mean body that ran | `o_s` |
|---|---|---|---|
| All 748, concurrency 4, 3 runs | 511 to 530 ms | 10.6 ms | 501 to 519 ms. Mostly timeouts, do not use as a per-mutant cost |
| Clean set, concurrency 4, 3 runs | 100 to 103 ms | 11.7 ms | 89 to 92 ms |
| Clean set, concurrency 1, 615 killed or survived mutants | 94 ms | 11.6 ms | **83 ms mean, 64 ms median, 124 ms p90** |
| Subset, concurrency 1, 192 killed or survived mutants, 2 runs | 90, 89 ms | 2.9 ms | 86 ms mean, 70 ms median |

The body time here is what StrykerJS reports for the tests that ran, which is 2.0 tests per mutant. One mutant is killed by the 5 s vitest test timeout. Without it the mean body is 3.4 ms.

What limits it:

1. A new worker thread per (mutant, spec file). A direct measurement of one `ctx.start([file])` on a warm vitest server takes 43 to 54 ms (8 spec files, median of 12 each). Of this, about 33 ms is not in any vitest phase (thread start, vitest runtime load, stop). Setup files take 2 ms, import and collection 3 to 10 ms, tests 1 to 6 ms, the test file glob 3 ms.
2. More than one spec file for some mutants. Mean 1.13 thread starts per mutant, maximum 8. The slowest normal mutants are `zip.ts` survivors with 8 files and about 500 ms.
3. Not measured: the difference between 45 ms and the 64 ms median. Candidates are StrykerJS process messages, instrumented code and failure diffs.

`isolate: false` does not help. It gave 45 to 55 ms and also a new thread for each `ctx.start`.

### Timeouts

- The wall-clock limit is `1.5 × net + 5000 ms + dry run overhead` (`core/dist/src/mutants/mutant-test-planner.js:124`). The dry run overhead is about 12 s here, so each runaway mutant holds a slot for about 17.6 s.
- 12 wall-clock timeouts use 199 to 213 of about 389 slot-seconds.
- The 44 hit-limit timeouts are cheap, about 76 ms each.
- For the last 24 to 27 s of the phase, only 2 mutants are running (`zipObject` `i--` and the `windowed` crash).

### Floor, concurrency 4, same 748 mutants

Body times: each of the 1410 tests ran 20 times in its own worker, median of the last 10 calls, median of 3 runs. "Busy" subtracts the event loop idle time.

| Needed pairs | Pairs | Warm wall floor | StrykerJS ÷ floor | Busy (CPU) floor | StrykerJS ÷ busy floor |
|---|---|---|---|---|---|
| No stop | 10,689 | 1.97 s | 49× | 0.066 s | 1465× |
| Stop at first kill, `coveredBy` order | 2,851 to 3,622 | 0.59 s | 165× | 0.023 s | 4160× |
| Stop at first kill, killer runs first | 1,064 | 0.31 s | 313× | 0.010 s | 9700× |

Clean set (16.4 s): 1.96 s (8.4×), 0.59 s (28×), 0.31 s (53×). Busy: 0.060 s (273×), 0.019 s, 0.008 s.

With first-call (cold) body times the three wall floors are 2.41, 0.78 and 0.41 s.

How to read the floor:

- 19 of 1410 tests sleep on real timers (`*Async`, `delay`). They hold 749 of 777 ms of the total warm body time. In the floor, 12 of them hold 85% of the sum. Sleep does not use a core, so "divided by cores" is not a hard limit for those pairs. The longest single body is 66 ms.
- The other tests are tiny: the median warm body is 0.015 ms. The busy floor is 25 µs per pair. A target of 1.5× the busy floor leaves about 12 µs per pair for everything else.
- For a mutant with a timeout the floor counts the baseline body time, not the loop budget. In "killer first" it counts one covered test, because the killer is not known.
- For a kill the floor uses the body time of the passing test. A failing test costs more (error and diff). This is not measured.
- For the 6 static mutants the needed set is `coveredBy` plus all tests in `compat/array/orderBy.spec.ts` and `sortBy.spec.ts`, the two files that call `zipObject` during collection. With all 1410 tests for each static mutant the no-stop floor is about 3.1 s.

## What the vitest runner does for each mutant

Paths: `R` = `@stryker-mutator/vitest-runner/dist/src/vitest-test-runner.js`, `S` = `stryker-setup.js` in the same folder, `V` = `vitest/dist/chunks/cli-api.BK8pd4xc.js`, `C` = `@vitest/runner/dist/chunk-artifact.js`.

| Question | Answer | Source |
|---|---|---|
| Reuse the process and the vite server? | Yes. One `createVitest` per runner process, with the transform cache in memory. | `R:126-140` |
| Reuse the worker? | No. `mutantRun` calls `ctx.start(files)`, and vitest makes a new `Worker` for each spec file, then terminates it. | `R:182-190`, `R:222`; `V:3518-3541`, `V:3480-3485`, `V:3160-3174` |
| Run setup files again? | Yes, once per spec file. The StrykerJS setup file is first in `setupFiles`. | `R:145-149`; `C:2413-2422`, `C:2450` |
| Import the test file again? | Yes, and all its imports, in the new thread. | `C:2457` |
| Collect again? | Yes. All tests of the file are collected, then the filter sets modes. | `C:2458-2476`, `C:2497` |
| Filter tests? | Yes. By file (`testFilesToRun`), and by one regex of all covered test names in `testNamePattern`. The regex applies to every selected file. Names are anchored only at the end. | `R:202-215` |
| Stop at first kill? | Yes, `bail: 1`. | `R:138` |
| Order of files? | Files that failed in the previous run go first, then longer files. This often runs the killer first. | `vitest/dist/chunks/coverage.DM_a_rWm.js:71-75`; results stored after each run, `V:13595-13597` |
| Switch the mutant on? | Runtime mutants: in `beforeAll`, after collection. Static mutants: in the setup file, before the test file import. | `S:16-23` |
| Loop guard? | `hitLimit` = 100 × dry run hits. | `S:8`; `mutant-test-planner.js:16,126` |

Checked by a probe in the setup file during a real run of the clean set at concurrency 1: 725 loads for 643 mutants, 725 different threads, 1 process, never a second load in the same thread.

## Static mutants

- This run has 6, all in `src/array/zipObject.ts`: 5 killed, 1 timeout. Two compat spec files call `zipObject` in a `describe` body, so it runs during collection.
- StrykerJS treats code that runs during collection the same as code that runs at module load: static means a hit with no current test.
- A static mutant gets no test filter (`mutant-test-planner.js:91-99`, `testFilter: undefined`) and activation `static` (`:148`). The runner then uses only `related` (`R:187-190`, `R:197-200`), which is 10 spec files and 83 tests for `zipObject.ts`.
- Static mutants go last (`core/dist/src/process/4-mutation-test-executor.js:140-151`). No process restart is needed, because the vitest runner reports `reloadEnvironment: true` (`R:34-36`).
- Cost in the full concurrency 1 run: median 132 ms for the 5 kills. The timeout took 20.4 s.
- The array files have few static mutants. A dry run over all of `src` finds 1121 static of 12,653 mutants (8.9%).

## Issues

1. **Verdicts are not stable.** 8 of 748 mutants changed status in 9 runs: 4 between Killed and Timeout, 4 between Timeout and RuntimeError. The clean runs add 3 more in `uniqWith.ts`. No mutant moved between Survived and a detected status. Compare Killed and Timeout as one class.
2. **RuntimeError hides runaway mutants.** In `windowed.ts` line 59, 1 mutant (concurrency 4) or 5 mutants (concurrency 1) crash the worker, and with it the runner process, after about 29 s. StrykerJS does not count them as detected.
3. **`coveredBy` is incomplete for static mutants.** All 5 static kills have a `killedBy` test that is not in `coveredBy`. The other 638 kills are consistent. Do not use `coveredBy` alone as the needed set for static mutants.
4. **The raw `o_s` formula misleads on this set.** It gives about 510 ms. The normal cost is about 83 ms.
5. **The corpus subset has a sleep floor, not a CPU floor.** A speed target needs a statement about sleeping tests.
6. **Limits of this work.** The timing reporter of the first 4 main runs lost its event data because of a bug in it. Their JSON reports are valid and are in `out/no-events/`. The `src/array` tests are small, so the result does not transfer to a repository with heavy tests or imports.

## Files

- Reference verdicts: `out/main-c4-1.json`. Other samples: `out/main-c4-{2,3,4}.json`, `out/c1-full.json`, `out/no-events/`.
- Events: `out/*.jsonl`. Analysis output: `out/analysis.txt`. Body times: `out/warm{1,2,3}.json`.
- `repo/` has its own `.git` and is 1.1 GB with `node_modules`.

## Repeat

```sh
cd spikes/stryker-baseline
cp -R ../../corpus/es-toolkit repo && cd repo
printf '\nnodeLinker: node-modules\n' >> .yarnrc.yml
sd -F "'.yarn/**/*']" "'.yarn/**/*', '**/node_modules/**', '**/.stryker-tmp/**']" vitest.config.mts
node .yarn/releases/yarn-4.12.0.cjs install
node .yarn/releases/yarn-4.12.0.cjs add -D @stryker-mutator/core@10.2.0 @stryker-mutator/vitest-runner@10.2.0
cp ../scripts/{stryker.config,timing-reporter,warm-runner,thread-probe,breakdown}.mjs ../scripts/vitest.warm.config.mts .

/usr/bin/time -l npx vitest run --reporter=json --reporter=default --outputFile=../stock1.json   # 3 times, stock1 to stock3
/usr/bin/time -p npx vitest run src/array/chunk.spec.ts                                          # 5 times
PROBE_OUT=../out/probe-isolate.jsonl node breakdown.mjs isolate
PROBE_OUT=../out/probe-no-isolate.jsonl node breakdown.mjs no-isolate
cd ..

A='src/array/*.ts,!src/array/*.spec.ts'
C="$A,!src/array/combinations.ts,!src/array/windowed.ts,!src/array/zipObject.ts"
for i in 1 2 3 4; do scripts/run-stryker.sh main-c4-$i 4 "$A"; done
for i in 1 2 3; do scripts/run-stryker.sh clean-c4-$i 4 "$C"; done
scripts/run-stryker.sh clean-c1 1 "$C"
scripts/run-stryker.sh c1-full 1 "$A"
for i in 1 2; do scripts/run-stryker.sh c1-subset-$i 1 "$(cat out/c1-subset.globs)"; done
scripts/run-stryker.sh allsrc-dry 4 'src/**/*.ts,!src/**/*.spec.ts' --dryRunOnly

cd repo
FILES=($(jq -r 'select(.event=="dry-run-completed")|.tests[].file' ../out/main-c4-1.jsonl | sort -u | sd '.*sandbox-[^/]*/' ''))
for i in 1 2 3; do npx vitest run --config vitest.warm.config.mts --reporter=json --outputFile=../out/warm$i.json $FILES; done
cd ..
node scripts/analyse.mjs main-c4-1:4 main-c4-2:4 main-c4-3:4 main-c4-4:4 clean-c4-1:4 clean-c4-2:4 clean-c4-3:4 clean-c1:1 c1-subset-1:1 c1-subset-2:1 c1-full:1 > out/analysis.txt
node scripts/top.mjs; node scripts/checks.mjs
node scripts/verdict-diff.mjs out/no-events/run0/main-c4.json out/no-events/main-c4-{1,2,3}.json out/main-c4-{1,2,3,4}.json out/c1-full.json
```

The probe of the real run added one `appendFileSync` line to `stryker-setup.js` in `node_modules`. The original file is restored. Its output is `out/probe-stryker.jsonl`.
