# tsmutant

Fast mutation testing for TypeScript and Vitest.

- **Fast.** Runs 16× to 106× faster than StrykerJS on TypeScript libraries. Uses Rust ([oxc](https://oxc.rs)), a unified instrumented build for Vitest, copy-on-write `fork()` snapshots on macOS and Linux, step limits instead of timeouts, a virtual clock, and runtime-observed caching.
- **Diff-scoped.** `--diff` mutates only lines changed since `HEAD` or a git revision, including untracked files.
- **Agent-friendly.** `-f compact` prints only surviving and uncovered mutants with `file:line`, the code change, and covering test files. Re-check fixes with `--mutants <ids>`.
- **Real Vitest projects.** Discovers source files from your Vitest tests and `src/**`. Supports Vitest 4, Vitest 5, and `vite-plus`, including `test.projects` workspaces, `vi.mock`, `setupFiles`, `jsdom`, `happy-dom`, Vite plugins, and Cloudflare Workers.

## Quick start

```sh
# Mutate uncommitted changes with compact output
npx tsmutant --diff -f compact

# Re-check specific surviving mutants after adding tests
npx tsmutant --mutants 12,57 -f compact

# Mutate changes against main and fail below 80% (exits 2)
npx tsmutant --diff origin/main --min-score 80

# Run the full project and write a Stryker-schema JSON report
npx tsmutant --report mutation-report.json
```

Put project defaults in `tsmutant.json` or the `"tsmutant"` field of `package.json`. See [docs/ci-and-agents.md](https://github.com/sdn90/tsmutant/blob/main/docs/ci-and-agents.md) for the config schema, an `AGENTS.md` snippet, and a GitHub Actions workflow.

## Install

Requires Node 22.18 or later and Vitest 4, Vitest 5, or `vite-plus` in the target project. Prebuilt binaries ship for macOS and Linux (`arm64` and `x64`):

```sh
npm install -D tsmutant
```

Or build from source with Rust 1.99.1 or later:

```sh
cargo install --git https://github.com/sdn90/tsmutant
```

## Benchmarks

Measured on macOS comparing tsmutant 0.1.0 against StrykerJS 10.2.0 ([benchmarks/README.md](https://github.com/sdn90/tsmutant/blob/main/benchmarks/README.md)):

| Project | Scope | Mutants | tsmutant | StrykerJS 10.2.0 | Speedup |
| --- | --- | ---: | ---: | ---: | ---: |
| [es-toolkit](https://github.com/toss/es-toolkit) | `src/array` (4 workers) | 750 | 1.06 s | 112 s | **106×** |
| es-toolkit | All of `src` (11 workers) | 12,730 | 44.9 s | 733 s | **16×** |
| es-toolkit | All of `src` (cached) | 12,730 | 24.1 s | not measured | |
| [OpenHands](https://github.com/OpenHands/OpenHands) | 64 React files (8 workers) | 2,699 | 1,992 s | 3,195 s | **1.6×** |

## Options

| Option | Effect |
| --- | --- |
| `--diff [REV]` | Mutate only lines changed since `REV`. Defaults to `HEAD` and includes new files. |
| `--mutants <IDS>` | Run only these comma-separated mutant IDs. |
| `--mutate <GLOB>` | Source globs to mutate. Defaults to modules imported by Vitest tests and `src/**`. |
| `-f, --format <FMT>` | Output format. One of `summary` (default), `compact`, `json`, `markdown`, or `github`. |
| `--min-score <PCT>` | Exit `2` if mutation score is below `PCT` (`0` to `100`). |
| `--fail-on-survivors` | Exit `2` if any mutant survives or has no coverage. |
| `--report <FILE>` | Write a Stryker-schema JSON report to `FILE` (off by default). |
| `-j, --jobs <N>` | Worker count. Defaults to CPU cores. |
| `--cache <DIR>` | Cache directory (default `node_modules/.cache/tsmutant`). Use `--no-cache` to disable. |
| `--run-loop <MODE>` | `auto` (default), `fast`, or `stock`. |
| `--load-mutants <MODE>` | `run` (default) or `ignore` (skip mutants observed during module load and setup). |
| `--evidence <MODE>` | `whole` (default) or `reaching` (reaching tests only). |

## Docs

- [docs/ci-and-agents.md](https://github.com/sdn90/tsmutant/blob/main/docs/ci-and-agents.md): config schema, `AGENTS.md` snippet, `npx` usage, and GitHub Actions workflow.
- [docs/design.md](https://github.com/sdn90/tsmutant/blob/main/docs/design.md): architecture and limits (Vitest 4, Vitest 5, and `vite-plus` on Node, without Jest, Vitest browser mode, or Yarn PnP).
- [benchmarks/README.md](https://github.com/sdn90/tsmutant/blob/main/benchmarks/README.md): timing methodology, verdict comparisons, and reproduction steps.

## License

MIT ([LICENSE](https://github.com/sdn90/tsmutant/blob/main/LICENSE)). Test fixtures carry their own licenses ([tests/fixtures/NOTICE.md](https://github.com/sdn90/tsmutant/blob/main/tests/fixtures/NOTICE.md)).
