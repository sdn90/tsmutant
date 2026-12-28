import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

import type { Plugin } from 'vite';
import type { TestModule, TestProject, Vitest } from 'vitest/node';

import { vitestDirectory } from '../vitest/location.ts';
import { choosePool, projectPool } from './pool/choose-pool.ts';
import type { PoolChoice } from './pool/choose-pool.ts';
import { runSpec } from './pool/spec-run.ts';
import type { SpecRun } from './pool/spec-run.ts';
import type { RunPlan, RunReport } from './run/plan.ts';

type VitestNode = typeof import('vitest/node');

const endAfterStopMs = 5000;

export interface RunLimits {
  readonly loadMs: number;
  readonly testsMs: number;
}

export interface OpenedVitest {
  readonly node: VitestNode;
  readonly vitest: Vitest;
  whenTestFileStarts: () => void;
  whenTestsStart: () => void;
}

function failWithEachCause(error: unknown): never {
  if (!(error instanceof AggregateError)) throw error;
  throw new Error([error.message, ...error.errors.map(String)].join('\n'), { cause: error });
}

function isBenchmarkProject({ config }: TestProject): boolean {
  const benchmark: object = Object(config.benchmark);
  return Reflect.get(benchmark, 'enabled') === true && 'projectName' in benchmark;
}

export async function loadVitest(root: string): Promise<VitestNode> {
  Object.assign(process.env, { TEST: 'true', VITEST: 'true' });
  process.env['NODE_ENV'] ??= 'test';
  return import(pathToFileURL(join(vitestDirectory(root), 'dist/node.js')).href);
}

export async function openVitest(
  root: string,
  plugins: readonly Plugin[],
): Promise<OpenedVitest> {
  const node = await loadVitest(root);
  const opened = {
    node,
    whenTestFileStarts: (): void => {},
    whenTestsStart: (): void => {},
  };
  const starting = node.createVitest(
    'test',
    {
      root,
      watch: false,
      reporters: [
        {
          onTestModuleQueued: () => opened.whenTestFileStarts(),
          onTestModuleCollected: () => opened.whenTestsStart(),
        },
      ],
      maxWorkers: 1,
      bail: 0,
      update: 'none',
      coverage: { enabled: false },
    },
    { plugins: [...plugins] },
  );
  const vitest = await starting.catch(failWithEachCause);
  return Object.assign(opened, { vitest });
}

export type FileRun =
  | {
      readonly kind: 'reported';
      readonly report: RunReport;
      readonly unhandledErrors: readonly string[];
      readonly loadMs: number;
      readonly wallMs: number;
    }
  | {
      readonly kind: 'stopped';
      readonly vitest: 'usable' | 'stuck';
      readonly wallMs: number;
    }
  | { readonly kind: 'lost'; readonly message: string; readonly wallMs: number };

const textOf = (error: unknown): string => {
  const { name, message } = Object(error) as { readonly name?: unknown; readonly message?: unknown };
  return message === undefined ? String(error) : `${String(name ?? 'Error')}: ${String(message)}`;
};

async function endsIn(work: Promise<unknown>, limitMs: number): Promise<boolean> {
  let timer: NodeJS.Timeout | undefined;
  const limit = new Promise<false>((resolve) => {
    timer = setTimeout(resolve, limitMs, false);
  });
  const end = work.then(
    () => true,
    () => true,
  );
  return Promise.race([end, limit]).finally(() => clearTimeout(timer));
}

const loadTimeOf = (testModule: TestModule): number => {
  const { setupDuration, collectDuration } = testModule.diagnostic();
  return setupDuration + collectDuration;
};

export async function projectsOfTestFiles(
  vitest: Vitest,
): Promise<ReadonlyMap<string, readonly TestProject[]>> {
  const projects = new Map<string, Set<TestProject>>();
  for (const { moduleId, pool, project } of await vitest.globTestSpecifications()) {
    if (pool === 'typescript' || isBenchmarkProject(project)) continue;
    const known = projects.get(moduleId);
    if (known === undefined) projects.set(moduleId, new Set([project]));
    else known.add(project);
  }
  const byName = (left: TestProject, right: TestProject): number => (left.name < right.name ? -1 : 1);
  return new Map([...projects].map(([testFile, ofFile]) => [testFile, [...ofFile].sort(byName)]));
}

const canKeepWorkerAfter: Record<
  Extract<RunReport, { readonly outcome: unknown }>['outcome']['kind'],
  boolean
> = {
  completed: true,
  passed: true,
  failed: true,
  'over-budget': false,
  'missing-tests': false,
  unsupported: false,
};

export class StockInstance {
  readonly #opened: OpenedVitest;
  readonly #projects: ReadonlyMap<string, readonly TestProject[]>;
  readonly #pools = new Map<TestProject, Promise<PoolChoice>>();

  private constructor(
    opened: OpenedVitest,
    projects: ReadonlyMap<string, readonly TestProject[]>,
  ) {
    this.#opened = opened;
    this.#projects = projects;
  }

  static async open(root: string, plugins: readonly Plugin[]): Promise<StockInstance> {
    const opened = await openVitest(root, plugins);
    return new StockInstance(opened, await projectsOfTestFiles(opened.vitest));
  }

  projectsOf(testFile: string): readonly TestProject[] {
    const projects = this.#projects.get(testFile);
    if (projects === undefined) throw new Error(`No vitest project has the test file ${testFile}`);
    return projects;
  }

  async run(
    project: TestProject,
    testFile: string,
    plan: RunPlan,
    limits: RunLimits | undefined,
  ): Promise<FileRun> {
    const choice = await this.#poolOf(project);
    if (choice.kind === 'stock' && choice.vitest === 'stuck') throw new Error(choice.reason);
    project.provide('tsmutantRun', plan);
    const run = await this.#runOnce(project, testFile, choice, limits);
    const hasClearEnd =
      run.kind === 'reported' &&
      run.unhandledErrors.length === 0 &&
      (run.report.kind === 'visit'
        ? true
        : run.report.kind === 'evidence-batch'
          ? run.report.results.every(
              ({ outcome }) => outcome !== null && canKeepWorkerAfter[outcome.kind],
            )
          : canKeepWorkerAfter[run.report.outcome.kind]);
    if (choice.kind === 'kept' && !hasClearEnd) choice.worker.retire();
    return run;
  }

  async close(): Promise<void> {
    await this.#opened.vitest.close();
  }

  #poolOf(project: TestProject): Promise<PoolChoice> {
    let choice = this.#pools.get(project);
    if (choice === undefined) {
      choice = choosePool(project, projectPool(this.#opened.node, project));
      this.#pools.set(project, choice);
    }
    return choice;
  }

  async #runOnce(
    project: TestProject,
    testFile: string,
    choice: PoolChoice,
    limits: RunLimits | undefined,
  ): Promise<FileRun> {
    let started = performance.now();
    let timer: NodeJS.Timeout | undefined;
    const overLimit = Promise.withResolvers<'over limit'>();
    const stopAfter = (ms: number): void => {
      clearTimeout(timer);
      timer = setTimeout(overLimit.resolve, ms, 'over limit');
    };
    this.#opened.whenTestFileStarts = () => {
      started = performance.now();
      if (limits !== undefined) stopAfter(limits.loadMs);
    };
    this.#opened.whenTestsStart = () => {
      if (limits !== undefined) stopAfter(limits.testsMs);
    };
    const running = runSpec(project.createSpecification(testFile));
    const run = await Promise.race([running, overLimit.promise]).finally(() => clearTimeout(timer));
    const wallMs = performance.now() - started;
    if (run === 'over limit') {
      this.#stop(choice);
      const isUsable =
        (await endsIn(running, endAfterStopMs)) &&
        !(choice.kind === 'kept' && choice.worker.state.kind === 'failed');
      return { kind: 'stopped', vitest: isUsable ? 'usable' : 'stuck', wallMs };
    }
    return this.#describe(project, run, wallMs);
  }

  #describe(project: TestProject, run: SpecRun, wallMs: number): FileRun {
    const unhandledErrors = project.config.dangerouslyIgnoreUnhandledErrors
      ? []
      : run.unhandledErrors.map(textOf);
    if (run.kind === 'interrupted') {
      return { kind: 'lost', message: unhandledErrors.join('\n') || run.cause, wallMs };
    }
    const report = run.testModule.meta().tsmutantRun;
    if (report === undefined) {
      const errors = [...run.testModule.errors().map(textOf), ...unhandledErrors];
      return { kind: 'lost', message: errors.join('\n') || 'no report', wallMs };
    }
    return {
      kind: 'reported',
      report,
      unhandledErrors,
      loadMs: loadTimeOf(run.testModule),
      wallMs,
    };
  }

  #stop(choice: PoolChoice): void {
    if (choice.kind === 'kept') {
      void choice.worker.kill();
      return;
    }
    const { vitest } = this.#opened;
    void vitest.cancelCurrentRun('keyboard-input');
    void vitest.cancelCurrentRun('keyboard-input');
  }
}
