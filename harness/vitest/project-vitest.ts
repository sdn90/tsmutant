import { createRequire } from 'node:module';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

import type { TestContext } from '@vitest/runner';
import type { SnapshotClient } from '@vitest/snapshot';

import type { ProjectSettings } from '../settings/project-settings.ts';
import { vitestDirectory } from './location.ts';
import { readOnlySnapshots } from './snapshots.ts';
import type { TestSignals } from './test-signals.ts';

type VitestIndex = typeof import('vitest');
type RunnerPackage = typeof import('@vitest/runner');
type RunnerUtilities = typeof import('@vitest/runner/utils');
type SnapshotEnvironmentPackage = typeof import('@vitest/snapshot/environment');
type StockRunner = InstanceType<VitestIndex['TestRunner']>;

export interface SpecRunner {
  readonly stock: StockRunner;
  readonly openSnapshots: (specPath: string) => Promise<void>;
  readonly closeSnapshots: () => void;
}

export type ImportFile = (filepath: string, source: 'collect' | 'setup') => Promise<unknown>;

export interface ProjectVitest {
  readonly index: VitestIndex;
  readonly runner: RunnerPackage;
  readonly utilities: RunnerUtilities;
  readonly importMetaEnv: object;
  readonly createRunner: (importFile: ImportFile, signals: TestSignals) => SpecRunner;
}

const booleanVariables = new Set<string | symbol>(['DEV', 'PROD', 'SSR']);

const importMetaEnv = new Proxy(process.env, {
  get: (variables, name) =>
    booleanVariables.has(name) ? Boolean(variables[String(name)]) : variables[String(name)],
  set(variables, name, value) {
    variables[String(name)] = booleanVariables.has(name) ? (value ? '1' : '') : value;
    return true;
  },
});

function setVitestEnvironment(settings: ProjectSettings): void {
  process.env['NODE_ENV'] ??= 'test';
  Object.assign(process.env, {
    ...settings.envDefines,
    TEST: 'true',
    VITEST: 'true',
    VITEST_MODE: 'RUN',
    VITEST_POOL_ID: '1',
    VITEST_WORKER_ID: '1',
    MODE: 'test',
    BASE_URL: '/',
    DEV: '1',
    PROD: '',
    SSR: '1',
    ...settings.env,
  });
}

export async function loadProjectVitest(
  root: string,
  settings: ProjectSettings,
): Promise<ProjectVitest> {
  const directory = vitestDirectory(root);
  const requireFromVitest = createRequire(join(directory, 'package.json'));
  const importFromVitest = (specifier: string): Promise<any> =>
    import(pathToFileURL(requireFromVitest.resolve(specifier)).href);

  setVitestEnvironment(settings);
  const timers: { setSafeTimers(): void } = await importFromVitest('@vitest/utils/timers');
  timers.setSafeTimers();
  const { NodeSnapshotEnvironment }: SnapshotEnvironmentPackage = await importFromVitest(
    '@vitest/snapshot/environment',
  );

  const { sequence, snapshotOptions, ...runnerConfig } = settings.runnerConfig;
  const config = {
    ...runnerConfig,
    globals: settings.globals,
    testTimeout: settings.testTimeout,
    hookTimeout: settings.hookTimeout,
    maxConcurrency: settings.maxConcurrency,
    passWithNoTests: settings.passWithNoTests,
    includeTaskLocation: false,
    setupFiles: [...settings.setupFiles],
    tags: [],
    sequence: {
      ...Object(sequence),
      hooks: settings.hookOrder,
      setupFiles: settings.setupFileOrder,
    },
    snapshotOptions: {
      ...Object(snapshotOptions),
      updateSnapshot: 'none',
      snapshotEnvironment: readOnlySnapshots(new NodeSnapshotEnvironment()),
    },
    experimental: { importDurations: { limit: 0 } },
  };
  Object.defineProperty(globalThis, '__vitest_worker__', {
    configurable: true,
    writable: true,
    value: {
      config,
      ctx: { pool: 'forks' },
      environment: { name: 'node' },
      evaluatedModules: new Map(),
      moduleExecutionInfo: new Map(),
      metaEnv: importMetaEnv,
      providedContext: {},
      onCleanup() {},
    },
  });

  const index: VitestIndex = await import(pathToFileURL(join(directory, 'dist/index.js')).href);
  const runner: RunnerPackage = await importFromVitest('@vitest/runner');
  const utilities: RunnerUtilities = await importFromVitest('@vitest/runner/utils');
  return {
    index,
    runner,
    utilities,
    importMetaEnv,
    createRunner(importFile, signals) {
      const stock = new index.TestRunner(config as never);
      Object.assign(stock, {
        importFile,
        extendTaskContext: (context: TestContext) =>
          signals.attach(index.TestRunner.prototype.extendTaskContext.call(stock, context)),
        trace: (_name: string, attributes: unknown, body?: () => unknown) =>
          (body ?? (attributes as () => unknown))(),
      });
      const snapshots = Reflect.get(stock, 'snapshotClient') as SnapshotClient;
      return {
        stock,
        openSnapshots: (specPath) => snapshots.setup(specPath, config.snapshotOptions as never),
        closeSnapshots: () => snapshots.clear(),
      };
    },
  };
}
