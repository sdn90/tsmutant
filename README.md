# tsmutant

Fast mutation testing for TypeScript and Vitest (4 & 5), built for AI coding agents and CI.

- **Fast:** 16–106× faster than StrykerJS on pure TypeScript libraries. Uses Rust ([oxc](https://oxc.rs)), persistent workers, step limits instead of timeouts, a virtual clock, content-addressed caching, and POSIX `fork()` snapshots.
- **Built for AI agents:** `--diff HEAD --format compact` prints only surviving mutants with `file:line`, code change, and covering test files—no giant JSON dumps. Re-verify fixes in seconds with `--mutants <ids>`.
- **Built for CI:** `--diff origin/main --format github --min-score 80` emits inline PR annotations and exits with code `2` below your score threshold.
- **Oracle-verified:** Default verdicts match running stock Vitest on plain mutated source (`tsmutant oracle` / `tsmutant compare`).

## Quick start

```sh
# AI agent inner loop: test uncommitted changes, compact survivor output
tsmutant run . --diff HEAD --format compact

# Re-check specific surviving mutants after adding tests
tsmutant run . --mutants 12,57 --format compact

# CI pull request gate with inline GitHub annotations (exits 2 if < 80%)
tsmutant run . --diff origin/main --format github --min-score 80

# Full project run (writes mutation-report.json)
tsmutant run path/to/project
```

Put project defaults in `tsmutant.json` or `"tsmutant"` in `package.json`. See [docs/ci-and-agents.md](docs/ci-and-agents.md) for a copy-paste GitHub Actions workflow, config schema, and `AGENTS.md` snippet.

## Install

Requires Rust 1.99.1+, Node 22.18+, and Vitest 4 or 5 in the target project.

```sh
cargo install --path .
```

## Benchmarks

Measured on macOS against StrykerJS 10.2.0 (full methodology and caveats in [benchmarks/README.md](benchmarks/README.md)):

| Project | Scope | Mutants | tsmutant | StrykerJS 10.2.0 | Speedup |
|---|---|---:|---:|---:|---:|
| [es-toolkit](https://github.com/toss/es-toolkit) | `src/array` (4 workers) | 750 | 1.06 s | 112 s | **106×** |
| es-toolkit | All of `src` (11 workers) | 12,730 | 44.9 s | 733 s | **16×** |
| es-toolkit | All of `src` (cached) | 12,730 | 24.1 s | — | — |
| [OpenHands](https://github.com/OpenHands/OpenHands) | 64 React files (8 workers) | 2,699 | 1,992 s | 3,195 s | **1.6×** |

## Key options

| Option | Effect |
|---|---|
| `--diff <REV>` | Mutate only lines changed since `<REV>` (new files included). |
| `--mutants <IDS>` | Run only these comma-separated mutant IDs. |
| `--format <FMT>` | `summary` (default), `compact`, `json`, `markdown`, or `github`. |
| `--min-score <PCT>` | Exit `2` if mutation score is below `<PCT>` (`0`–`100`). |
| `--fail-on-survivors` | Exit `2` if any mutant survives or has no coverage. |
| `--mutate <GLOB>` | Source globs to mutate (default `src/**`, repeatable). |
| `--run-loop <MODE>` | `auto` (default), `fast` (Vitest 4), or `stock` (Vitest 4 & 5). |
| `--load-mutants <MODE>` | `run` (default) or `ignore` (skip load/setup-observed mutants). |
| `--evidence <MODE>` | `whole` (default, strict parity) or `reaching` (reaching tests only). |
| `--cache <DIR>` / `--no-cache` | Content-addressed cache directory (default `node_modules/.cache/tsmutant`). |

## Docs & development

- **CI, `tsmutant.json`, `npx`, and AI agents:** [docs/ci-and-agents.md](docs/ci-and-agents.md)
- **Architecture & limits:** [docs/design.md](docs/design.md) (Vitest 4 & 5 on Node; no Jest, Vitest browser mode, or Yarn PnP)
- **Benchmarks & oracle verification:** [benchmarks/README.md](benchmarks/README.md)

```sh
cargo test --bin tsmutant && cargo clippy --all-targets -- -D warnings
```

## License

MIT ([LICENSE](LICENSE)). Test fixtures carry their own licenses ([tests/fixtures/NOTICE.md](tests/fixtures/NOTICE.md)).
