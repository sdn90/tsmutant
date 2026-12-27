import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

import type { TestContext } from '@vitest/runner';
import type { SnapshotClient } from '@vitest/snapshot';
import type { SnapshotEnvironment } from '@vitest/snapshot/environment';

import { json, object, text } from '../parse.ts';
import type { ProjectSettings } from '../settings/project-settings.ts';
import { vitestDirectory } from './location.ts';
import { readOnlySnapshots } from './snapshots.ts';
import { taskUtilities } from './task-utilities.ts';
import type { TaskUtilities } from './task-utilities.ts';
import type { TestSignals } from './test-signals.ts';

type VitestIndex = typeof import('vitest');
type RunnerPackage = typeof import('@vitest/runner');
type StockRunner = InstanceType<VitestIndex['TestRunner']>;

export interface VitestRunnerApi {
  readonly collectTests: RunnerPackage['collectTests'];
  readonly createTaskCollector: RunnerPackage['createTaskCollector'];
  readonly getCurrentSuite: RunnerPackage['getCurrentSuite'];
  readonly getHooks: RunnerPackage['getHooks'];
  readonly afterAll: VitestIndex['afterAll'];
  readonly afterEach: VitestIndex['afterEach'];
  readonly beforeAll: VitestIndex['beforeAll'];
  readonly beforeEach: VitestIndex['beforeEach'];
  readonly describe: VitestIndex['describe'];
  readonly suite: VitestIndex['suite'];
}

export interface SpecRunner {
  readonly stock: StockRunner;
  readonly openSnapshots: (specPath: string) => Promise<void>;
  readonly closeSnapshots: () => void;
}

export type ImportFile = (filepath: string, source: 'collect' | 'setup') => Promise<unknown>;

export interface ProjectVitest {
  readonly index: VitestIndex;
  readonly runner: VitestRunnerApi;
  readonly utilities: TaskUtilities;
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

function vitestMajorVersion(directory: string): number {
  const path = join(directory, 'package.json');
  const { version } = object(json(readFileSync(path, 'utf8'), path), path);
  return Number.parseInt(text(version, `${path}.version`), 10);
}

interface LoadedEntries {
  readonly index: VitestIndex;
  readonly runner: VitestRunnerApi;
  readonly snapshotEnvironment: SnapshotEnvironment;
}

async function loadVitestEntries(directory: string): Promise<LoadedEntries> {
  const majorVersion = vitestMajorVersion(directory);
  const requireFromVitest = createRequire(join(directory, 'package.json'));
  const importFromVitest = (specifier: string): Promise<any> =>
    import(pathToFileURL(requireFromVitest.resolve(specifier)).href);
  const importDist = (file: string): Promise<any> =>
    import(pathToFileURL(join(directory, 'dist', file)).href);

  if (majorVersion === 4) {
    const timers: { setSafeTimers(): void } = await importFromVitest('@vitest/utils/timers');
    timers.setSafeTimers();
    const { NodeSnapshotEnvironment }: { NodeSnapshotEnvironment: new () => SnapshotEnvironment } =
      await importFromVitest('@vitest/snapshot/environment');
    const index: VitestIndex = await importDist('index.js');
    const runner: RunnerPackage = await importFromVitest('@vitest/runner');
    return {
      index,
      runner: {
        collectTests: runner.collectTests,
        createTaskCollector: runner.createTaskCollector,
        getCurrentSuite: runner.getCurrentSuite,
        getHooks: runner.getHooks,
        afterAll: index.afterAll,
        afterEach: index.afterEach,
        beforeAll: index.beforeAll,
        beforeEach: index.beforeEach,
        describe: index.describe,
        suite: index.suite,
      },
      snapshotEnvironment: new NodeSnapshotEnvironment(),
    };
  }

  const browser: {
    readonly setSafeTimers: () => void;
    readonly collectTests: RunnerPackage['collectTests'];
  } = await importDist('browser.js');
  browser.setSafeTimers();
  const runtime: { readonly VitestSnapshotEnvironment: new () => SnapshotEnvironment } =
    await importDist('runtime.js');
  const index: VitestIndex = await importDist('index.js');
  const runnerClass = index.TestRunner as unknown as Pick<
    VitestRunnerApi,
    'createTaskCollector' | 'getCurrentSuite'
  > & { readonly getSuiteHooks: VitestRunnerApi['getHooks'] };
  return {
    index,
    runner: {
      collectTests: browser.collectTests,
      createTaskCollector: runnerClass.createTaskCollector,
      getCurrentSuite: runnerClass.getCurrentSuite,
      getHooks: runnerClass.getSuiteHooks,
      afterAll: index.afterAll,
      afterEach: index.afterEach,
      beforeAll: index.beforeAll,
      beforeEach: index.beforeEach,
      describe: index.describe,
      suite: index.suite,
    },
    snapshotEnvironment: new runtime.VitestSnapshotEnvironment(),
  };
}

export async function loadProjectVitest(
  root: string,
  settings: ProjectSettings,
): Promise<ProjectVitest> {
  const directory = vitestDirectory(root);
  setVitestEnvironment(settings);
  const { index, runner, snapshotEnvironment } = await loadVitestEntries(directory);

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
      snapshotEnvironment: readOnlySnapshots(snapshotEnvironment),
    },
    experimental: { importDurations: { limit: 0 }, viteModuleRunner: true },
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
      durations: { environment: 0, prepare: 0, fetch: 0 },
      metaEnv: importMetaEnv,
      providedContext: {},
      onCleanup() {},
    },
  });

  return {
    index,
    runner,
    utilities: taskUtilities,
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
