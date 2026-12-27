# tsmutant

Fast mutation testing for TypeScript and Vitest (4 & 5).

- **Fast:** 16–106× faster than StrykerJS on pure TypeScript libraries—powered by Rust ([oxc](https://oxc.rs)), persistent workers, step limits instead of timeouts, a virtual clock, and content-addressed caching.
- **Diff-scoped:** `--diff` mutates only the lines you changed, so feedback takes seconds instead of hours.
- **Agent-friendly:** `-f compact` prints only surviving mutants with `file:line`, code change, and covering test files—no giant JSON dumps. Re-check fixes in seconds with `--mutants <ids>`.
- **Real Vitest setups:** Supports Vitest 4 & 5, `vi.mock`, `setupFiles`, `jsdom`/`happy-dom`, Vite plugins, and Cloudflare Workers.

## Quick start

```sh
# Test uncommitted changes (compact output for AI agents)
npx tsmutant --diff -f compact

# Re-check specific surviving mutants after adding tests
npx tsmutant --mutants 12,57 -f compact

# Gate a pull request with inline GitHub annotations (exits 2 if < 80%)
npx tsmutant --diff origin/main -f github --min-score 80

# Full project run with a JSON report
npx tsmutant --report mutation-report.json
```

Put project defaults in `tsmutant.json` or `"tsmutant"` in `package.json`. See [docs/ci-and-agents.md](https://github.com/sdn90/tsmutant/blob/main/docs/ci-and-agents.md) for a GitHub Actions workflow, config schema, and `AGENTS.md` snippet.

## Install

Requires Node 22.18+ and Vitest 4 or 5 in the target project. Prebuilt binaries are published for macOS and Linux (`arm64` / `x64`):

```sh
npm install -D tsmutant
```

Or build from source (requires Rust 1.99.1+):

```sh
cargo install --git https://github.com/sdn90/tsmutant
```

## Benchmarks

Measured on macOS against StrykerJS 10.2.0 ([full details](https://github.com/sdn90/tsmutant/blob/main/benchmarks/README.md)):

| Project | Scope | Mutants | tsmutant | StrykerJS 10.2.0 | Speedup |
|---|---|---:|---:|---:|---:|
| [es-toolkit](https://github.com/toss/es-toolkit) | `src/array` (4 workers) | 750 | 1.06 s | 112 s | **106×** |
| es-toolkit | All of `src` (11 workers) | 12,730 | 44.9 s | 733 s | **16×** |
| es-toolkit | All of `src` (cached) | 12,730 | 24.1 s | — | — |
| [OpenHands](https://github.com/OpenHands/OpenHands) | 64 React files (8 workers) | 2,699 | 1,992 s | 3,195 s | **1.6×** |

## Options

| Option | Effect |
|---|---|
| `--diff [REV]` | Mutate only lines changed since `REV` (defaults to `HEAD`, new files included). |
| `--mutants <IDS>` | Run only these comma-separated mutant IDs. |
| `-f, --format <FMT>` | `summary` (default), `compact`, `json`, `markdown`, or `github`. |
| `--min-score <PCT>` | Exit `2` if mutation score is below `<PCT>` (`0`–`100`). |
| `--fail-on-survivors` | Exit `2` if any mutant survives or has no coverage. |
| `--report <FILE>` | Write a Stryker-schema JSON report to `FILE` (off by default). |
| `-j, --jobs <N>` | Worker count (default: CPU cores). |
| `--mutate <GLOB>` | Source globs to mutate (default: `src/**`, or modules imported by tests). |
| `--run-loop <MODE>` | `auto` (default), `fast` (Vitest 4 & 5), or `stock` (Vitest 4 & 5). |
| `--load-mutants <MODE>` | `run` (default) or `ignore` (skip load/setup-observed mutants). |
| `--evidence <MODE>` | `whole` (default) or `reaching` (reaching tests only). |
| `--cache <DIR>` / `--no-cache` | Content-addressed cache directory (default `node_modules/.cache/tsmutant`). |

## Docs

- **CI, `tsmutant.json`, `npx`, and AI agents:** [docs/ci-and-agents.md](https://github.com/sdn90/tsmutant/blob/main/docs/ci-and-agents.md)
- **Architecture & limits:** [docs/design.md](https://github.com/sdn90/tsmutant/blob/main/docs/design.md) (Vitest 4 & 5 on Node; no Jest, Vitest browser mode, or Yarn PnP)
- **Benchmarks & correctness:** [benchmarks/README.md](https://github.com/sdn90/tsmutant/blob/main/benchmarks/README.md)

## License

MIT ([LICENSE](https://github.com/sdn90/tsmutant/blob/main/LICENSE)). Test fixtures carry their own licenses ([tests/fixtures/NOTICE.md](https://github.com/sdn90/tsmutant/blob/main/tests/fixtures/NOTICE.md)).
