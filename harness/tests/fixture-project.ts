import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { TestContext } from 'node:test';

import { WorkerClient } from '../dev/worker-client.ts';
import type { EvidenceReply, TestId, TestSelection, CountsByTest } from '../protocol.ts';
import type { ProjectSettings } from '../settings/project-settings.ts';

interface FixtureModule {
  readonly imports?: readonly string[];
  readonly unsupportedImports?: Readonly<Record<string, string>>;
  readonly source?: string;
  readonly baseline: string;
  readonly mutant?: string;
}

const mutantsPerModule = 10;

const nodeSettings: ProjectSettings = {
  environment: 'node',
  globals: false,
  unsupported: [],
  testTimeout: 5000,
  hookTimeout: 10_000,
  maxConcurrency: 5,
  hookOrder: 'stack',
  setupFiles: [],
  setupFileOrder: 'list',
  passWithNoTests: false,
  env: {},
  envDefines: {},
  defines: {},
  replaceDefines: [],
  runnerConfig: {
    root: '/',
    allowOnly: true,
    fakeTimers: {},
    expect: {},
    sequence: {},
    snapshotOptions: {},
  },
};

export interface FixtureWorker {
  readonly root: string;
  readonly client: WorkerClient;
  readonly trace: () => string[];
  readonly fileNumber: (spec: string) => number;
  readonly evidence: (
    spec: string,
    mutant: number | null,
    limits?: {
      readonly selection?: TestSelection;
      readonly knownFailing?: readonly TestId[];
      readonly stepBudget?: CountsByTest;
      readonly timerBudget?: CountsByTest;
      readonly wallClockLimitMs?: number;
    },
  ) => Promise<EvidenceReply>;
}

export async function startFixture(
  context: TestContext,
  modules: Readonly<Record<string, FixtureModule>>,
  settings: Partial<ProjectSettings> = {},
): Promise<FixtureWorker> {
  const root = mkdtempSync(join(tmpdir(), 'tsmutant-fixture-'));
  const tracePath = join(root, 'trace.txt');
  symlinkSync(join(import.meta.dirname, '../node_modules'), join(root, 'node_modules'));
  mkdirSync(join(root, 'modules'));
  writeFileSync(tracePath, '');

  const trace = `const trace = (event) => process.getBuiltinModule('node:fs').appendFileSync(${JSON.stringify(tracePath)}, event + '\\n');`;
  const names = Object.keys(modules);
  const entries = names.map((name, index) => {
    const { imports = [], unsupportedImports = {}, source = '', baseline, mutant = baseline } = modules[name]!;
    writeFileSync(join(root, name), source);
    writeFileSync(join(root, `modules/${index}.baseline.js`), `${trace}${baseline}`);
    writeFileSync(join(root, `modules/${index}.mutant.js`), `${trace}${mutant}`);
    return {
      id: join(root, name),
      baseline: `modules/${index}.baseline.js`,
      mutant: `modules/${index}.mutant.js`,
      dependencies: [
        ...imports.map((specifier) => {
          if (specifier.startsWith('./')) return { specifier, module: join(root, specifier) };
          if (specifier.startsWith('node:')) return { specifier, builtin: specifier };
          return { specifier, external: join(root, 'node_modules/vitest/dist/index.js') };
        }),
        ...Object.entries(unsupportedImports).map(([specifier, unsupported]) => ({
          specifier,
          unsupported,
        })),
      ],
      mutants: { first: 1, count: mutantsPerModule },
    };
  });
  const specs = names.filter((name) => name.endsWith('.spec.ts'));
  const testFiles = specs.map((name, id) => ({ id, module: join(root, name) }));
  writeFileSync(
    join(root, 'manifest.json'),
    JSON.stringify({ root, modules: entries, testFiles, mutants: [] }),
  );
  const setupFiles = (settings.setupFiles ?? []).map((name) => join(root, name));
  writeFileSync(
    join(root, 'settings.json'),
    JSON.stringify({ ...nodeSettings, ...settings, setupFiles }),
  );

  const client = await WorkerClient.start(root, join(root, 'settings.json'));
  context.after(async () => {
    await client.stop();
    rmSync(root, { recursive: true });
  });
  const fileNumber = (spec: string): number => specs.indexOf(spec);
  return {
    root,
    client,
    fileNumber,
    trace: () => readFileSync(tracePath, 'utf8').split('\n').slice(0, -1),
    evidence: (spec, mutant, limits = {}) =>
      client.evidence({
        file: fileNumber(spec),
        mutant,
        selection: { kind: 'whole' },
        knownFailing: [],
        stepBudget: { outsideTests: 1000, tests: {} },
        timerBudget: { outsideTests: 1000, tests: {} },
        wallClockLimitMs: 5000,
        ...limits,
      }),
  };
}

export const testTimeoutMessage = (limitMs: number): string =>
  `Error: Test timed out in ${limitMs}ms.\nIf this is a long-running test, pass a timeout value as the last argument or configure it globally with "testTimeout".`;

export const specModule = (body: string, imports: readonly string[] = []): FixtureModule => ({
  imports: ['vitest', ...imports],
  baseline: `const { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it, vi } = await __vite_ssr_import__('vitest');\n${body}`,
});
