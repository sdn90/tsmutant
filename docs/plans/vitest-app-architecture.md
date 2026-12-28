# Vitest App Architecture Plan

Direction: freeze the fast loop for pure Node unit tests (zero new Vite/Vitest parity features), and build real-world Vite/Vitest app support on real Vitest + runtime-observed caching + owned `fork()` snapshots.

## Track A — Done & Merged (`main`, base `92ae437`)

| Item | Status | Commit | Summary |
| --- | --- | --- | --- |
| Vite-driven auto `--mutate` & Vitest 5 layout guard | Done | `1d69698` | `find_auto_source_files` unions `vitest_imports`, Rust import graph, `--diff` files, and `src/**` (filtered by helpers and `coverage.exclude`) instead of short-circuiting on `src/**`. Fixes `pim` (`1,132 -> 3,569` mutants including `server/domain.ts`). Refuses fast loop when Vitest 5 lacks `dist/browser.js` or `dist/runtime.js`. |
| Per-test repeatability | Done | `1c67815` | Splits `CompletedRun::behaves_like` into `has_same_structure_as` + `unrepeatable_tests_against`. Deterministic sibling tests keep subset coverage `[det, unrep...]` while unreached imported mutants cover `[unrep...]`; `can_batch_mutant` and `RecordedBaseline::of` reject files with any unrepeatable test; `Reach::widen_to` takes max steps and unions mutant sets. |
| Runtime-observed cache keys | Done | `b6d7e9e` | `harness/observe/inputs.ts` observes `process.env` reads (`envAll` on `ownKeys`), `process.loadEnvFile`, `node:fs`/`node:fs/promises`, `process.dlopen`, `node:sqlite`, and external-effect calls (`fetch`, `WebSocket`, `http`/`https`/`net`/`tls`/`dgram`/`dns`, `child_process`, `worker_threads`). Removes static `BuiltinReachesOutside` and `NameReachesOutside` refusals from `cache/key.rs`. Two-level store key `<base_key>-<observed_digest>` under format `tsmutant results 2`. |
| Wave 1 polish (cost-gate, per-package scoping, absent probes, skip reporting) | Done | `fd8d996` | Collapses `CoveringSet::Subset` to `Whole` deterministically when `whole.steps >= 1_000` and `subset.steps * 2 >= whole.steps` (`pfinanace` `date.ts`: `24.10 s -> 17.84 s`, `314 -> 264` runs). Scopes `ofPackages` per package name via call stacks so `clock.test.ts`/`client.test.ts` stop inheriting `loadedNativeAddon` (`pfinanace` `date.ts` cache2: `0/9 -> 2/9` files, `49` runs reused). Allows absent outside-project `access`/`exists`/`lstat`/`stat` probes as `fsReads` (`whichrouter` `format.ts` cache2: `0/2 -> 2/2` files, `198` runs reused, `0.23 s` total vs `~49 s` cold). Surfaces mid-run invalidations with `Refusal::ChangedDuringRun`. |

### Track A Follow-ups (Not Blocking)

- `tsmutant mutants <project>` in `src/cli.rs` still defaults to `src/**` instead of sharing the auto-discovery union used by `tsmutant run`.
- `docs/design.md` ("The result cache" and repeatability text at line 40) and `README.md` (`--mutate` default) need updating to match Track A behavior.
- Stock files still include non-graph project files in their base key (so a `README.md` edit invalidates stock files while module edits stay scoped).
- `vmThreads`, `vmForks`, and Workers-runtime pools currently refuse caching because the observer cannot run inside them.
- `observe/inputs.ts` does not observe native file reads inside third-party plugins, `util.inspect(process.env)`, or `$VAR` expansion inside `.env` files.

## Track B — In Progress (`feat/track-b-vitest-engine`, base `3197611`)

| Item | Status | Commit | Scope |
| --- | --- | --- | --- |
| Single 3-mode build | Done | `79ebcfa` | Added O(N) `unified_build` (`record ? helper : ternary` with leaf shortcut and `evalBinary`/`evalTruth` for nested sites), late-activated `wholeIds` carrier support, single `files` output in `instrumented_source.rs`, and single `StockInstance` per `StockLane` across `baseline`/`evidence`/`evidenceBatch`/`visit`. Verified 0 violations across 43,223 behaviour-oracle evals, depth-30 nested binary, 237 loop-step mutants, 40/40 `stock::`/`cache::`/`cache_counterexamples::`, 35/35 `stock-plugin`/`visit-snapshot`, `saigon-racer` (`20 K / 8 S / 1 NC`), and `inventory-shopify` (`21 K / 4 T / 32 S`). |
| Owned Vitest `fork()` worker & per-test snapshots | Done | `4fd846f` | Added `socketpair`-backed `forkWithChannel`/`reapChild`, `FramedChannel`, `OwnedForkPool`, `fork-worker.ts` (template -> run child -> trial child with read-only birpc RPC relay and unhandled-error capture), `Symbol.for('tsmutant.trialForkHost')` bridge, per-test `startBefore` snapshots in `visit.ts` with per-boundary null-branch control, `test_order`/`first_test_reaching`, whole-file visit promotion (`after_whole_visit`), and multi-pass `WorkUnit::Visit` scheduling (net `-598` LOC after deleting `KeptWorker`, `renewal/`, `probe/`, `start-check`, `messages`, `worker-reuse`, `file-snapshot`, and `silenceChildIpc()`). Verified `tsc` clean, `clippy` clean, `233/233` Rust unit tests, `40/40` `stock::`/`cache::`/`cache_counterexamples::`, `39/39` `stock-plugin`/`visit-snapshot`, `8/8` `fork-pool`, `3/3` `fork-snapshot`, `17/17` `observed-inputs`, `19/19` `observe`/`unsupported`/`vite-plus`, `saigon-racer` (`20 K / 8 S / 1 NC`, `14.12 s -> 11.28 s`), `inventory-shopify` (`25 K / 32 S` matching `21 K / 4 T / 32 S`, `sync.test.ts` `42` single -> `32` visit + `3` single + `4` confirm, `load 8.2 s -> 1.92 s`, `tests 49.6 s -> 30.97 s`, `mutants 34.10 s -> 27.44 s`), and `whichrouter` Vitest 5 (`53 K / 102 S / 134 NC`, warm cache `2/2` files / `198` runs reused, `0.23 s`). |
| Multi-project `SpecId` | Pending | — | Key specs by `(path, project, pool, env, configDigest)` so `test.projects` workspaces run natively without collapsing projects. |
