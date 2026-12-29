# Use tsmutant in CI and with AI agents

A mutation run on a diff answers one question: do the tests check the code that changed? A mutant that survives in a changed line shows a behavior that no test checks.

The project needs Node 22.18 or newer and Vitest 4, Vitest 5, or `vite-plus`. To use a local build instead of a release binary, build with `cargo install --path .` and set `TSMUTANT_BINARY` to its path.

## Check a pull request with GitHub Actions

Copy this file to `.github/workflows/mutation.yml`:

```yaml
name: Mutation tests

on:
  pull_request:
    branches: [main]

permissions:
  contents: read

jobs:
  mutation:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
        with:
          fetch-depth: 0
      - uses: actions/setup-node@v7
        with:
          node-version: 26
          cache: npm
      - run: npm ci
      - uses: actions/cache/restore@v6
        with:
          path: node_modules/.cache/tsmutant
          key: tsmutant-${{ runner.os }}-${{ github.run_id }}-${{ github.run_attempt }}
          restore-keys: tsmutant-${{ runner.os }}-
      - run: npx --yes tsmutant --diff origin/main --format github --min-score 80
      - uses: actions/cache/save@v6
        if: always()
        with:
          path: node_modules/.cache/tsmutant
          key: tsmutant-${{ runner.os }}-${{ github.run_id }}-${{ github.run_attempt }}
```

Keep these 3 details:

- `fetch-depth: 0` downloads `origin/main`. Without it, `--diff origin/main` fails because the revision is unknown.
- The cache step comes after `npm ci`, because `npm ci` deletes `node_modules`.
- The save step has `if: always()`. Without it, a run below the minimum score loses its results, and the next run starts again from zero.

`--format github` writes each surviving or uncovered mutant as an annotation on the pull request. `--min-score 80` makes the job fail when the mutation score is below 80.

## Run the agent loop

1. Change the code and its tests. Make sure that the tests pass.
2. Test the mutants in the lines that are not committed, new files included:

   ```sh
   npx tsmutant --diff --format compact
   ```

3. For each surviving mutant, write a test that passes on the current code and fails on the mutant.
4. Test only those mutants again, with the ids from step 2:

   ```sh
   npx tsmutant --mutants 12,57 --format compact
   ```

5. When these mutants are killed, do step 2 again.

A mutant id is valid only while the source files and the `--mutate` patterns stay the same. A change to a test keeps the ids. After a change to a source file, start again at step 2.

To compare with a branch and not with the last commit, use `--diff "$(git merge-base origin/main HEAD)"`. On a branch that is behind `main`, `--diff origin/main` also selects lines that changed only on `main`.

## Set project defaults

Put `tsmutant.json` in the project directory. Each field is optional:

```json
{
  "mutate": ["src/**"],
  "jobs": 4,
  "runLoop": "auto",
  "loadMutants": "run",
  "evidence": "whole",
  "report": "mutation-report.json",
  "cache": "node_modules/.cache/tsmutant",
  "minScore": 80,
  "failOnSurvivors": false,
  "format": "compact"
}
```

| Field | Type | Value |
|---|---|---|
| `mutate` | array of strings | Globs of the source files to mutate. When omitted, tsmutant mutates modules imported by Vitest tests and `src/**`. |
| `jobs` | integer, 1 or more | Number of lanes that do processor work |
| `runLoop` | string | `auto`, `fast` or `stock` |
| `loadMutants` | string | `run` or `ignore`, for mutants that run during module load and setup |
| `evidence` | string | `whole` or `reaching` |
| `report` | string | Path of the JSON report |
| `cache` | string | Cache directory |
| `noCache` | boolean | `true` runs each test again and stores no results. Do not use it together with `cache` |
| `minScore` | number | Lowest mutation score that passes |
| `failOnSurvivors` | boolean | `true` makes the run fail when any mutant survives or has no coverage |
| `format` | string | Output format, such as `compact` or `github` |

The same object can be the `"tsmutant"` field of `package.json`. When both exist, tsmutant reads only `tsmutant.json` and does not merge them. An unknown field is an error, so a typo cannot turn off a check.

## Teach a coding agent

Copy this text to `AGENTS.md`, or to a skill file:

```markdown
## Mutation tests

After you change source code and its tests pass, check the tests with tsmutant:

1. Run `npx tsmutant --diff --format compact`.
2. Read each surviving mutant. It is a change to the code that no test detects.
3. Write a test for the behavior that the mutant breaks. The test must pass on the current code.
4. Run `npx tsmutant --mutants <ids> --format compact` with the ids of the survivors.
5. Repeat until no mutant survives, or until each survivor is equivalent.

Rules:

- Test the behavior that a caller can observe. Do not copy the implementation into an assertion.
- Do not change source code only to remove a mutant.
- An equivalent mutant does not change any behavior. Do not write a test for it. Name it in your report and say why it is equivalent.
- `NoCoverage` means that no test runs the code. Write a test that reaches it first.
- `Ignored` means that tsmutant has no verdict. Do not count it as killed.
- Mutant ids change when a source file changes. Run step 1 again after each source change.
```

## Install the binary with npx

The npm package has no dependencies. It downloads the release binary for macOS or Linux with glibc, on arm64 or x64, and checks its SHA256 value.

- The binary goes to `node_modules/.cache/tsmutant-bin` when the current directory has `node_modules`, and to `~/.cache/tsmutant` when it does not.
- `TSMUTANT_BINARY=/path/to/tsmutant` uses that binary and downloads nothing.
