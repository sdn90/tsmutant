# Second corpus: OpenHands

The second corpus is [OpenHands](https://github.com/OpenHands/OpenHands), a React 19 and Vite 8 web app with an MIT licence.

| Item | Value |
|---|---|
| Repository | `https://github.com/OpenHands/OpenHands` |
| Commit | `2136d7a71bb3ee437514a5382f5eb761a1efb66e` (2026-08-04) |
| Path | `corpus/openhands` |
| vitest | 4.1.10 |
| Tests | 4,240 in 539 files: 4,226 pass, 5 skipped, 9 todo |
| Stock wall time | 58.6 to 85.3 s (3 runs) |

The commit is not the newest one. The project moved to vitest 5 on 2026-09-22 (`941acff07`), and the last vitest 4 commit (`941acff07^`) has about 6,700 test calls in 720 files. That is more than 5,000 tests, the limit for a corpus here. Vitest 5 and `vite-plus` support were added after this corpus selection on 2026-12-26.

The stock tests need `NODE_OPTIONS=--no-experimental-webstorage` on Node 26. See [Changes](#changes-to-the-installed-copy).

## Candidates

The facts come from the files of each project on 2026-12-26. "Files" counts test files. "Tests" is the measured count where a run was done. Else it is the count of `it(` and `test(` calls, which is an estimate. Each project uses TypeScript, React and Testing Library.

| Project (commit, folder) | Licence | vitest | DOM | Setup file | Files with `vi.mock` / `vi.hoisted` | Path alias | Files / tests | Full run passes | `globals`, snapshot files | Result |
|---|---|---|---|---|---|---|---|---|---|---|
| OpenHands (`2136d7a71`) | MIT | 4.1.10 | jsdom | yes | 250 / 67 | `#/`, `resolve.tsconfigPaths` | 539 / 4,240 (measured) | yes | no, 1 | **Pick** |
| headlamp (`fe28ef0da`, `frontend`) | Apache-2.0 | 4.1.12 | jsdom | yes | 274 / 134 | `resolve.alias`, 1 to 4 module redirects | 499 / 8,007 (measured) | yes | yes, 2 (and storybook snapshots) | **Reserve**: too many tests |
| goose (`31ef50e7f`, `ui/desktop`) | Apache-2.0 | 4.1.11 | jsdom | yes | 52 / 14 | configured, no file uses it | 120 / ~890 | not run | yes, 0 | No file uses the alias |
| chatbox (`e552f139a`) | GPL-3.0 | 4.1.10 | `node` by default | none in the config | 351 / 249 | yes | 957 / ~8,200 | not run | yes, 0 | Licence, size |
| Roo-Code (`b867ec914`, `webview-ui`) | Apache-2.0 | 3.2 | jsdom | yes | 82 / 5 | yes | 111 / ~1,200 | not run | yes, 0 | vitest 3 |
| Cline (`9989d1432`, `apps/vscode/webview-ui`) | Apache-2.0 | 3.0 | not checked | not checked | 57 / 24 | not checked | 90 / ~650 | not run | not checked, 0 | vitest 3 |
| excalidraw (`c2afe49b0`) | MIT | 3.0.6 | jsdom | not checked | 20 / 8 | not checked | 187 / ~3,000 | not run | not checked, 19 | vitest 3 |
| Cline (`9989d1432`, `sdk/packages/ui`) | Apache-2.0 | 4.0 | jsdom | not checked | 0 / 0 | not checked | 45 / ~400 | not run | not checked, 0 | No `vi.mock` |

Rejected from `package.json` alone, because they did not use Vitest 4 at the time: actualbudget, cherry-studio, homarr and lobe-chat (vitest 5 at the newest commit), continue, jan, dyad, qwen-code and gemini-cli (vitest 3).

The reserve is headlamp. It passes 3 of 3 runs and it has `globals: true`, `vite-plugin-svgr`, `vite-plugin-node-polyfills` and storybook snapshot tests. It fails only the limit of 5,000 tests. goose is in the limits, but no file uses its alias.

## Install

```sh
cd corpus
git clone https://github.com/OpenHands/OpenHands openhands
cd openhands
git checkout 2136d7a71bb3ee437514a5382f5eb761a1efb66e
npm ci
git checkout public/mockServiceWorker.js
npm run make-i18n
NODE_OPTIONS=--no-experimental-webstorage npx vitest run
```

The stock command of the project is `npm test`, which is `npm run make-i18n && vitest run`.

## Changes to the installed copy

No tracked file differs from the commit. `git status` is clean.

1. `npm ci` rewrote `public/mockServiceWorker.js`. `git checkout` restored it.
2. `npm run make-i18n` made ignored files: `public/locales/` and `src/i18n/declaration.ts`.
3. Each test run has `NODE_OPTIONS=--no-experimental-webstorage`.

Reason for item 3: without it, 14 tests in 2 files fail on Node 26.13.1, the same 14 tests in each of 3 runs, with `TypeError: Cannot read properties of undefined (reading 'clear')` on `localStorage.clear()`. The CI of the project uses Node 24.15. The probable cause is the built-in `localStorage` of Node 26, which hides the one of jsdom. The failures are in:

- `__tests__/components/automations/recommended-automations.test.tsx` (13 tests)
- `__tests__/api/cloud/conversation-runtime-info.test.ts` (1 test: `AgentServerConversationService.getRuntimeConversation local mode targets the conversation_url host (not the active backend host) and forwards X-Session-API-Key`)

## Stock test runs

Machine: Node 26.13.1, npm 11.20.0, macOS 27.2. Command: `npx vitest run`, with the `NODE_OPTIONS` value above. Processor time is `user` plus `sys`.

| Run | Files (pass, skipped) | Tests (pass, fail, skipped, todo) | Wall time | Processor time | 1-minute load before |
|---|---|---|---|---|---|
| 1 | 538, 1 | 4,226, 0, 5, 9 | 85.3 s | 582 s | 44 |
| 2 | 538, 1 | 4,226, 0, 5, 9 | 58.6 s | 524 s | 106 |
| 3 | 538, 1 | 4,226, 0, 5, 9 | 63.1 s | 540 s | 122 |

The status of each test is the same in the 3 runs. No test changes between runs. Other work ran on the machine, so the wall times have noise.

One more run had all network access blocked except localhost (`sandbox-exec`). It passed with the same counts.

### Runs of the reserve

headlamp, command `npx vitest run` after `npm ci` and `npm run make-version` in `frontend/`, no other change. It is installed at `corpus/headlamp`.

| Run | Files | Tests passed | Wall time | Processor time |
|---|---|---|---|---|
| 1 | 499 | 8,007 of 8,007 | 136.1 s | 689 s |
| 2 | 499 | 8,007 of 8,007 | 111.2 s | 678 s |
| 3 | 499 | 8,007 of 8,007 | 90.3 s | 662 s |

## Feature use

Counted with `rg` in the 539 test files (`__tests__/` and `src/`), except where the row says source.

| Feature | Files |
|---|---|
| Test files | 539 |
| `vi.mock` | 250 |
| `vi.hoisted` | 67 |
| `vi.useFakeTimers` | 8 |
| `test.extend` or `it.extend` | 0 |
| Snapshot matchers | 1 |
| Testing Library | 312 |
| Alias `#/`, test files and helpers | 490 |
| Alias `#/` as the `vi.mock` target | 208 |
| `// @vitest-environment node` | 17 |
| `vi.doMock` | 2 |
| Source files with a CSS or asset import | 127 (126 `svg?react`, 2 CSS) |

### vitest settings (`vite.config.ts`)

| Setting | Value |
|---|---|
| `environment` | `jsdom` |
| `setupFiles` | `vitest.setup.ts` (starts an MSW server, stubs globals) |
| `globals` | not set (false) |
| `pool` | not set (the default, `forks`) |
| `projects` | none |
| `testTimeout`, `hookTimeout` | 30,000 ms |
| `server.deps.inline` | `@openhands/typescript-client` |
| `exclude` | the defaults and `tests` |
| `define` | `__EXTENSIONS_SKILLS_DIR__` |
| `resolve.tsconfigPaths` | `true` |
| Plugins | `vite-plugin-svgr`, `@tailwindcss/vite`, 2 local serve plugins, `reactRouter()` only outside vitest |

A root `__mocks__/zustand.ts` also replaces the `zustand` package.

## An early `tsmutant run`

This run used an early release build with `--no-cache`, before tsmutant had the stock run loop. Both findings are from that build. The current version runs all test files of this project in stock vitest. See [docs/design.md](../design.md) and [benchmarks/README.md](../../benchmarks/README.md).

**Finding 1: tsmutant stops responding on this project.** The settings step (`harness/settings/resolve.ts`) writes `settings.json` in about 2 s, then its Node process does not exit. A process sample shows an `fsevents` watcher thread. tsmutant waits for the process without a limit. The run showed no output for 13 minutes, and was then stopped.

**Finding 2: every test file is excluded.** For a measurement, a preload script (`--require`) made the settings process exit after it wrote its file. The source was not changed. The run then ended in 3.8 s:

| Output | Value |
|---|---|
| Mutants | 54,126 |
| NoCoverage | 410 |
| Ignored | 53,716 |
| Killed, Survived, Timeout | 0 |
| Excluded test files | 510, each with `unsupported: project setting: setupFiles` |
| Unsupported settings | `setupFiles`, `defines` |
| Evidence runs | 0 |

The summary names only `setupFiles` for each file. So the output does not show which files would also fail because of `vi.mock`, `vi.hoisted` or the DOM environment.
