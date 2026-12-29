# StrykerJS setup on OpenHands

StrykerJS 10.2.0 works on a copy of OpenHands. A subset run of 60 mutants passed. A full run was not done.

Corpus: see [docs/corpora/openhands.md](../docs/corpora/openhands.md) (commit `2136d7a71`, vitest 4.1.10, Node 26.13.1).

## Commands

```sh
cd corpus
cp -Rc openhands openhands-stryker
cd openhands-stryker
npm install --no-save @stryker-mutator/core@10.2.0 @stryker-mutator/vitest-runner@10.2.0

NODE_OPTIONS=--no-experimental-webstorage npx vitest run

cp ../../benchmarks/timing-reporter.mjs .
# write stryker.baseline.config.mjs (content below)

OUT=../../benchmarks/out
mkdir -p $OUT
uptime
NODE_OPTIONS=--no-experimental-webstorage REPORT=$OUT/openhands-subset.json TIMING_OUT=$OUT/openhands-subset.jsonl \
  /usr/bin/time -p npx stryker run stryker.baseline.config.mjs \
  --mutate 'src/components/shared/buttons/back-nav-button.tsx,src/utils/format-time-delta.ts' --concurrency 4
uptime

# Mutant count and full dry run. Runs no mutant.
NODE_OPTIONS=--no-experimental-webstorage REPORT=$OUT/openhands-dryall.json TIMING_OUT=$OUT/openhands-dryall-nobail.jsonl \
  /usr/bin/time -p npx stryker run stryker.baseline.config.mjs --dryRunOnly --disableBail --concurrency 1
```

A later `npm install` removes the two `--no-save` packages or restores version 9.6.1.

## Config: `stryker.baseline.config.mjs`

```js
export default {
  testRunner: 'vitest',
  plugins: ['@stryker-mutator/vitest-runner', './timing-reporter.mjs'],
  reporters: ['clear-text', 'json', 'timing'],
  clearTextReporter: { logTests: false, reportTests: false, reportMutants: false },
  mutate: ['src/**/*.{ts,tsx}', '!src/**/*.{test,spec}.{ts,tsx}'],
  coverageAnalysis: 'perTest',
  ignoreStatic: false,
  dryRunTimeoutMinutes: 60,
  jsonReporter: { fileName: process.env.REPORT },
  cleanTempDir: 'always',
};
```

## Files that are mutated

Globs: `src/**/*.{ts,tsx}` without `src/**/*.{test,spec}.{ts,tsx}`. StrykerJS found 1,071 files (measured).

- This follows the tsmutant 0.1.0 default (`src/**` without test files, before Vite-driven source discovery). `src` has no `.js` files.
- It includes `src/mocks`, `src/fixtures`, `src/dev`, the `.d.ts` files and the ignored file `src/i18n/declaration.ts`.
- The own StrykerJS config of the project excludes these folders and `.d.ts` files.
- The two file lists were not compared.

## Deviations from the es-toolkit setup

| Deviation | Reason |
|---|---|
| Config file is `stryker.baseline.config.mjs`, not `stryker.config.mjs` | The project has a tracked `stryker.config.mjs`. The test `__tests__/scripts/stryker-setup.test.ts` checks its `mutate` entries. A replacement fails the dry run. |
| `npm install --no-save` | The same test requires version 9.6.1 in `package.json`. With a saved 10.2.0, 1 test failed (measured). The installed version is 10.2.0. |
| `NODE_OPTIONS=--no-experimental-webstorage` | The stock tests need it on Node 26. |
| `dryRunTimeoutMinutes: 60` | The full dry run passed the default of 5 minutes (measured, load about 40 to 60). |
| `mutate` is in the config, not in `MUTATE` | The subset uses `--mutate`. |
| `concurrency` is on the command line, not in `CONC` | The commands above set it for each run. |
| `coverageAnalysis: 'perTest'`, `ignoreStatic: false` are written out | They are the defaults. No change in behavior. |
| `--disableBail` for the full dry run check only | It lists all failures, not only the first. Mutant runs keep `bail`. |

Not changed: StrykerJS 10.2.0, `timeoutMS`, `timeoutFactor`, `disableTypeChecks` (default `true`), `related` (default `true`), `cleanTempDir: 'always'`, the reporters. The es-toolkit changes to `.yarnrc.yml` and `test.exclude` do not apply. No source or test file changed. `git status` of the copy shows only the 2 new files.

The subset run was done before `dryRunTimeoutMinutes` was added.

## Stock suite in the copy (measured)

538 files passed, 1 skipped (539). 4,226 tests pass, 5 skipped, 9 todo (4,240). Wall time 83.1 s, load 89 before and 73 after.

## Smoke check

Other heavy work ran on this machine. These times show that the setup works. They are not a benchmark.

| Quantity | Value (measured) |
|---|---|
| Wall time | 114.6 s (user 224.7 s, sys 44.9 s) |
| Initial test run | 61 s, 279 tests (net 18.5 s, overhead 43.4 s) |
| Mutation phase | 50.3 s at concurrency 4 |
| Mutants | 60 |
| Killed / Survived | 46 / 14 |
| Timeout / NoCoverage / errors | 0 / 0 / 0 |
| Static mutants | 0 |
| Load (1, 5, 15 min) before | 55.8, 79.2, 69.0 |
| Load after | 51.5, 70.9, 67.0 |

## Full dry run (measured)

| Quantity | Value |
|---|---|
| Mutants | 53,717 in 1,071 files |
| Initial test run | 10 min 22 s, 3,958 tests in 510 files (net 104 s, overhead 518 s), load 120 to 145 |
| Mutants with per-test coverage | 41,831 |
| Mutants with static coverage | 4,762 |

The count of 3,958 is less than 4,240 because `related` runs only test files that import a mutated file.

**Warning: one test can fail the dry run.** The first full dry run with `bail` stopped at `DeleteProfileModal calls deleteProfile and shows success toast on successful delete` (`Number of calls: 0`). The test passed alone on stock vitest (`forks` and `threads`), in a related-only StrykerJS dry run, and in the second full dry run. The cause is not known. A probable cause is the 1 s default of `waitFor` under load (guess). A full run can abort for this reason. It can also count such a failure as a false kill.

## Estimate of a full run at concurrency 4

| Part | Value | Kind |
|---|---|---|
| Mutants | 53,717 | measured |
| Not covered | 7,100 to 11,900 | derived from the two coverage counts (their overlap is not known) |
| Covered, not static | 37,100 to 41,800 | derived |
| Static | 4,762 | measured |
| Cost per normal mutant, one slot | 1 to 3.4 s | guess. 3.4 s is the subset (50.3 s × 4 ÷ 60). 1 s is about one test file |
| Cost per static mutant, one slot | 10 to 120 s | guess, not measured |
| Normal mutants | 3 to 10 h | guess |
| Static mutants | 3 to 40 h | guess |
| **Total** | **6 to 50 h** | guess |

- A static mutant runs all tests of all related test files. A survivor in a widely imported module can run almost the whole suite.
- A timeout mutant is expensive. The limit includes the dry run overhead. With an overhead of 518 s, one runaway mutant holds a slot for about 9 minutes or more (derived from the formula in [spikes/stryker-baseline/RESULT.md](../spikes/stryker-baseline/RESULT.md)).
- A quiet machine gives a shorter dry run, shorter limits and lower times. The range does not include this effect.
- To narrow the range, run a random sample of files first, with static mutants in it.
