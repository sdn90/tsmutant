import { equal, ok } from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { StockLane } from '../stock/lane.ts';
import { loadForkAddon } from '../stock/snapshot/fork.ts';

const binaryPath = process.env['TSMUTANT_BINARY'];
const binary = binaryPath === undefined ? undefined : resolve(binaryPath);
const skipWithoutBinary = binary === undefined && 'TSMUTANT_BINARY is not set';
const installed = join(import.meta.dirname, '../node_modules');
const settingsResolver = join(import.meta.dirname, '../stock/settings/resolve.ts');
const noLimit = 1_000_000;

interface RecordedMutant {
  readonly id: number;
  readonly module: string;
  readonly replacement: string;
}

interface Manifest {
  readonly mutants: readonly RecordedMutant[];
  readonly testFiles: readonly { readonly id: number; readonly module: string }[];
}

function createVisitFixture(
  context: Pick<TestContext, 'after'>,
  files: Readonly<Record<string, string>>,
) {
  const directory = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-visit-test-')));
  const root = join(directory, 'project');
  const buildDir = join(directory, 'build');
  const instrumentedDir = join(directory, 'instrumented');
  const settingsFile = join(directory, 'settings.json');
  context.after(() => rmSync(directory, { recursive: true, force: true }));

  mkdirSync(join(root, 'node_modules'), { recursive: true });
  for (const name of readdirSync(installed).filter((entry) => !entry.startsWith('.'))) {
    symlinkSync(join(installed, name), join(root, 'node_modules', name));
  }
  const write = (name: string, text: string): void => {
    const path = join(root, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, text);
  };
  write('package.json', '{ "type": "module" }');
  for (const [name, text] of Object.entries(files)) write(name, text);

  execFileSync(process.execPath, [settingsResolver, root, settingsFile], {
    cwd: root,
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  execFileSync(binary!, ['build', root, `--out=${buildDir}`, `--settings=${settingsFile}`]);
  execFileSync(binary!, ['instrument', root, `--out=${instrumentedDir}`, `--settings=${settingsFile}`]);
  const manifest = JSON.parse(readFileSync(join(buildDir, 'manifest.json'), 'utf8')) as Manifest;

  const lane = new StockLane({
    root,
    testFiles: new Map(manifest.testFiles.map((file) => [file.id, file.module])),
    instrumentedSource: instrumentedDir,
    cacheDirectory: join(directory, 'lane'),
  });
  context.after(async () => {
    await lane.close();
    process.exitCode = undefined;
  });

  const nameOf = (path: string): string => path.slice(root.length + 1);
  return {
    lane,
    fileId: (name: string) => manifest.testFiles.find(({ module }) => nameOf(module) === name)!.id,
    mutantId: (module: string, replacement: string) => {
      const found = manifest.mutants.filter(
        (mutant) => nameOf(mutant.module) === module && mutant.replacement === replacement,
      );
      if (found.length !== 1) {
        const known = manifest.mutants.filter((mutant) => nameOf(mutant.module) === module);
        throw new Error(
          `${module} has ${found.length} mutants ${replacement}: ${JSON.stringify(known)}`,
        );
      }
      return found[0]!.id;
    },
    allMutants: (module: string) =>
      manifest.mutants.filter((mutant) => nameOf(mutant.module) === module).map((m) => m.id),
  };
}

test(
  'StockLane.visit runs forked passing and failing trials past a tight hookTimeout',
  { skip: skipWithoutBinary },
  async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }

    const fixture = createVisitFixture(t, {
      'vitest.config.ts': `
        import { defineConfig } from 'vitest/config';
        export default defineConfig({
          test: { pool: 'forks', hookTimeout: 500, testTimeout: 5000 },
        });
      `,
      'src/math.ts': `
        export function classify(x: number): number {
          const doubled = x * 2;
          if (doubled > 0) return doubled;
          return 0;
        }
      `,
      'tests/math.test.ts': `
        import { expect, it } from 'vitest';
        import { classify } from '../src/math';

        const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

        it('classifies positive numbers after delay', async () => {
          await delay(300);
          expect(classify(3)).toBe(6);
        });
      `,
    });

    const killed = fixture.mutantId('src/math.ts', 'x / 2');
    const survived = fixture.mutantId('src/math.ts', 'doubled >= 0');
    const reply = await fixture.lane.visit({
      kind: 'visit',
      request: 1,
      file: fixture.fileId('tests/math.test.ts'),
      knownFailing: [],
      trials: [
        {
          mutant: survived,
          selection: { kind: 'whole' },
          stepBudget: { outsideTests: noLimit, tests: {} },
          wallClockLimitMs: 5000,
        },
        {
          mutant: killed,
          selection: { kind: 'whole' },
          stepBudget: { outsideTests: noLimit, tests: {} },
          wallClockLimitMs: 5000,
        },
      ],
    });

    equal(reply.kind, 'visit');
    equal(reply.trials.length, 2);
    equal(reply.trials[0]!.mutant, survived);
    equal(reply.trials[0]!.outcome.kind, 'passed');
    equal(reply.trials[1]!.mutant, killed);
    equal(reply.trials[1]!.outcome.kind, 'failed');
    ok(reply.loadMs >= 0);
    ok(reply.cpuMs >= 0);
    ok(reply.wallMs >= 550);
  },
);

test(
  'StockLane.visit short-circuits remaining trials when null-branch control fails',
  { skip: skipWithoutBinary },
  async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }

    const fixture = createVisitFixture(t, {
      'vitest.config.ts': `
        import { defineConfig } from 'vitest/config';
        export default defineConfig({
          test: { pool: 'forks', hookTimeout: 500, testTimeout: 5000 },
        });
      `,
      'src/calc.ts': `
        export function value(x: number): number {
          return x + 1;
        }
      `,
      'tests/calc.test.ts': `
        import { expect, it } from 'vitest';
        import { value } from '../src/calc';

        it('always fails under null branch', () => {
          expect(value(1)).toBe(999);
        });
      `,
    });

    const ids = fixture.allMutants('src/calc.ts');
    ok(ids.length >= 2);
    const reply = await fixture.lane.visit({
      kind: 'visit',
      request: 2,
      file: fixture.fileId('tests/calc.test.ts'),
      knownFailing: [],
      trials: ids.slice(0, 2).map((mutant) => ({
        mutant,
        selection: { kind: 'whole' },
        stepBudget: { outsideTests: noLimit, tests: {} },
        wallClockLimitMs: 5000,
      })),
    });

    equal(reply.trials.length, 2);
    equal(reply.trials[0]!.outcome.kind, 'needs-separate-load');
    if (reply.trials[0]!.outcome.kind === 'needs-separate-load') {
      equal(reply.trials[0]!.outcome.reason, 'null-branch-failed');
    }
    equal(reply.trials[1]!.outcome.kind, 'needs-separate-load');
    if (reply.trials[1]!.outcome.kind === 'needs-separate-load') {
      equal(reply.trials[1]!.outcome.reason, 'null-branch-failed');
    }
    equal(reply.trials[1]!.wallMs, 0);
  },
);

test(
  'StockLane.visit short-circuits remaining trials when event loop has active handle',
  { skip: skipWithoutBinary },
  async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }

    const fixture = createVisitFixture(t, {
      'vitest.config.ts': `
        import { defineConfig } from 'vitest/config';
        export default defineConfig({
          test: { pool: 'forks', hookTimeout: 500, testTimeout: 5000 },
        });
      `,
      'src/calc.ts': `
        export function value(x: number): number {
          return x + 1;
        }
      `,
      'tests/calc.test.ts': `
        import { createServer } from 'node:net';
        import { afterAll, expect, it } from 'vitest';
        import { value } from '../src/calc';

        const server = createServer();
        server.listen(0, '127.0.0.1');
        afterAll(() => new Promise<void>((resolve) => server.close(() => resolve())));

        it('computes value with open socket handle', () => {
          expect(value(1)).toBe(2);
        });
      `,
    });

    const ids = fixture.allMutants('src/calc.ts');
    ok(ids.length >= 2);
    const reply = await fixture.lane.visit({
      kind: 'visit',
      request: 3,
      file: fixture.fileId('tests/calc.test.ts'),
      knownFailing: [],
      trials: ids.slice(0, 2).map((mutant) => ({
        mutant,
        selection: { kind: 'whole' },
        stepBudget: { outsideTests: noLimit, tests: {} },
        wallClockLimitMs: 5000,
      })),
    });

    equal(reply.trials.length, 2);
    equal(reply.trials[0]!.outcome.kind, 'needs-separate-load');
    if (reply.trials[0]!.outcome.kind === 'needs-separate-load') {
      equal(reply.trials[0]!.outcome.reason, 'active-handle');
    }
    equal(reply.trials[1]!.outcome.kind, 'needs-separate-load');
    if (reply.trials[1]!.outcome.kind === 'needs-separate-load') {
      equal(reply.trials[1]!.outcome.reason, 'active-handle');
    }
    equal(reply.trials[1]!.wallMs, 0);
  },
);

test(
  'StockLane.visit runs async WebAssembly.instantiate inside forked trials',
  { skip: skipWithoutBinary },
  async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }

    const fixture = createVisitFixture(t, {
      'vitest.config.ts': `
        import { defineConfig } from 'vitest/config';
        export default defineConfig({
          test: { pool: 'forks', hookTimeout: 500, testTimeout: 5000 },
        });
      `,
      'src/wasm.ts': `
        const emptyModule = new Uint8Array([0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]);
        export async function checkWasm(flag: boolean): Promise<boolean> {
          await WebAssembly.instantiate(emptyModule);
          return flag;
        }
      `,
      'tests/wasm.test.ts': `
        import { expect, it } from 'vitest';
        import { checkWasm } from '../src/wasm';

        it('instantiates wasm inside forked child', async () => {
          expect(await checkWasm(true)).toBe(true);
        });
      `,
    });

    const ids = fixture.allMutants('src/wasm.ts');
    ok(ids.length >= 2);
    const reply = await fixture.lane.visit({
      kind: 'visit',
      request: 4,
      file: fixture.fileId('tests/wasm.test.ts'),
      knownFailing: [],
      trials: ids.slice(0, 2).map((mutant) => ({
        mutant,
        selection: { kind: 'whole' },
        stepBudget: { outsideTests: noLimit, tests: {} },
        wallClockLimitMs: 3000,
      })),
    });

    equal(reply.trials.length, 2);
    for (const trial of reply.trials) {
      ok(
        trial.outcome.kind === 'passed' || trial.outcome.kind === 'failed',
        `expected passed or failed, got ${JSON.stringify(trial.outcome)}`,
      );
    }
  },
);

test(
  'StockLane.visit forks before startBefore test so earlier slow test runs once on trunk',
  { skip: skipWithoutBinary },
  async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }

    const fixture = createVisitFixture(t, {
      'vitest.config.ts': `
        import { defineConfig } from 'vitest/config';
        export default defineConfig({
          test: { pool: 'forks', hookTimeout: 500, testTimeout: 5000 },
        });
      `,
      'src/calc.ts': `
        export function scale(x: number): number {
          return x * 2;
        }
        export function shift(x: number): number {
          return x + 10;
        }
      `,
      'tests/calc.test.ts': `
        import { expect, it } from 'vitest';
        import { scale, shift } from '../src/calc';

        const delay = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
        let shared = 0;

        it('slow setup test runs once', async () => {
          await delay(250);
          shared = 3;
          expect(shared).toBe(3);
        });

        it('reads shared state and calls scale', () => {
          expect(scale(shared)).toBe(6);
        });

        it('checks shift', () => {
          expect(shift(shared)).toBe(13);
        });
      `,
    });

    const killedScale = fixture.mutantId('src/calc.ts', 'x / 2');
    const killedShift = fixture.mutantId('src/calc.ts', 'x - 10');
    const reply = await fixture.lane.visit({
      kind: 'visit',
      request: 5,
      file: fixture.fileId('tests/calc.test.ts'),
      knownFailing: [],
      trials: [
        {
          mutant: killedScale,
          startBefore: 'reads shared state and calls scale',
          selection: { kind: 'whole' },
          stepBudget: { outsideTests: noLimit, tests: {} },
          wallClockLimitMs: 5000,
        },
        {
          mutant: killedShift,
          startBefore: 'checks shift',
          selection: { kind: 'whole' },
          stepBudget: { outsideTests: noLimit, tests: {} },
          wallClockLimitMs: 5000,
        },
      ],
    });

    equal(reply.trials.length, 2);
    equal(reply.trials[0]!.outcome.kind, 'failed');
    equal(reply.trials[1]!.outcome.kind, 'failed');
    ok(reply.trials[0]!.wallMs < 200, `expected trial 0 to skip slow test 1, wallMs=${reply.trials[0]!.wallMs}`);
    ok(reply.trials[1]!.wallMs < 200, `expected trial 1 to skip slow test 1, wallMs=${reply.trials[1]!.wallMs}`);
  },
);

test(
  'StockLane.visit relays dynamic import RPC inside forked trial child',
  { skip: skipWithoutBinary },
  async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }

    const fixture = createVisitFixture(t, {
      'vitest.config.ts': `
        import { defineConfig } from 'vitest/config';
        export default defineConfig({
          test: { pool: 'forks', hookTimeout: 500, testTimeout: 5000 },
        });
      `,
      'src/lazy.ts': `
        export function doubled(x: number): number {
          return x * 2;
        }
      `,
      'src/entry.ts': `
        export async function loadAndDouble(flag: boolean): Promise<number> {
          if (!flag) return 0;
          const mod = await import('./lazy');
          return mod.doubled(5);
        }
      `,
      'tests/entry.test.ts': `
        import { expect, it } from 'vitest';
        import { loadAndDouble } from '../src/entry';

        it('dynamically imports inside trial', async () => {
          expect(await loadAndDouble(true)).toBe(10);
        });
      `,
    });

    const killed = fixture.mutantId('src/entry.ts', 'true');
    const reply = await fixture.lane.visit({
      kind: 'visit',
      request: 6,
      file: fixture.fileId('tests/entry.test.ts'),
      knownFailing: [],
      trials: [
        {
          mutant: killed,
          startBefore: 'dynamically imports inside trial',
          selection: { kind: 'whole' },
          stepBudget: { outsideTests: noLimit, tests: {} },
          wallClockLimitMs: 5000,
        },
      ],
    });

    equal(reply.trials.length, 1);
    equal(reply.trials[0]!.outcome.kind, 'failed');
  },
);

test(
  'StockLane.visit captures unhandled rejections inside forked trial child',
  { skip: skipWithoutBinary },
  async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }

    const fixture = createVisitFixture(t, {
      'vitest.config.ts': `
        import { defineConfig } from 'vitest/config';
        export default defineConfig({
          test: { pool: 'forks', hookTimeout: 500, testTimeout: 5000 },
        });
      `,
      'src/reject.ts': `
        export function maybeReject(flag: boolean): void {
          if (flag) return;
          void Promise.reject(new Error('unhandled boom'));
        }
      `,
      'tests/reject.test.ts': `
        import { it } from 'vitest';
        import { maybeReject } from '../src/reject';

        it('runs cleanly unless mutant rejects asynchronously', async () => {
          maybeReject(true);
          await new Promise((resolve) => setTimeout(resolve, 20));
        });
      `,
    });

    const killed = fixture.mutantId('src/reject.ts', 'false');
    const reply = await fixture.lane.visit({
      kind: 'visit',
      request: 7,
      file: fixture.fileId('tests/reject.test.ts'),
      knownFailing: [],
      trials: [
        {
          mutant: killed,
          startBefore: 'runs cleanly unless mutant rejects asynchronously',
          selection: { kind: 'whole' },
          stepBudget: { outsideTests: noLimit, tests: {} },
          wallClockLimitMs: 5000,
        },
      ],
    });

    equal(reply.trials.length, 1);
    equal(reply.trials[0]!.outcome.kind, 'failed');
    if (reply.trials[0]!.outcome.kind === 'failed') {
      ok(reply.trials[0]!.outcome.message.includes('Unhandled error'), reply.trials[0]!.outcome.message);
    }
  },
);

test(
  'StockLane.visit short-circuits remaining trials when beforeEach null-branch control fails',
  { skip: skipWithoutBinary },
  async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }

    const fixture = createVisitFixture(t, {
      'vitest.config.ts': `
        import { defineConfig } from 'vitest/config';
        export default defineConfig({
          test: { pool: 'forks', hookTimeout: 500, testTimeout: 5000 },
        });
      `,
      'src/pair.ts': `
        export function inc(x: number): number {
          return x + 1;
        }
      `,
      'tests/pair.test.ts': `
        import { expect, it } from 'vitest';
        import { inc } from '../src/pair';

        it('passes first', () => {
          expect(true).toBe(true);
        });

        it('fails under null branch', () => {
          expect(inc(1)).toBe(999);
        });
      `,
    });

    const ids = fixture.allMutants('src/pair.ts');
    ok(ids.length >= 2);
    const reply = await fixture.lane.visit({
      kind: 'visit',
      request: 8,
      file: fixture.fileId('tests/pair.test.ts'),
      knownFailing: [],
      trials: ids.slice(0, 2).map((mutant) => ({
        mutant,
        startBefore: 'fails under null branch',
        selection: { kind: 'whole' },
        stepBudget: { outsideTests: noLimit, tests: {} },
        wallClockLimitMs: 5000,
      })),
    });

    equal(reply.trials.length, 2);
    for (const trial of reply.trials) {
      equal(trial.outcome.kind, 'needs-separate-load');
      if (trial.outcome.kind === 'needs-separate-load') {
        equal(trial.outcome.reason, 'null-branch-failed');
      }
    }
  },
);
