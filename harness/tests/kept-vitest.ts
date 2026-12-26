import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import type { TestContext } from 'node:test';

import type { InlineConfig, PoolRunnerInitializer, TestProject } from 'vitest/node';

import { choosePool, projectPool } from '../stock/pool/choose-pool.ts';
import type { PoolChoice } from '../stock/pool/choose-pool.ts';
import type { KeptWorker, WorkerLife } from '../stock/pool/kept-worker.ts';
import { runSpec } from '../stock/pool/spec-run.ts';
import type { SpecRun } from '../stock/pool/spec-run.ts';
import { vitestDirectory } from '../vitest/location.ts';

import './kept-worker/provided.ts';

export const fixtureRoot = join(import.meta.dirname, 'kept-worker');
export const poolNames = ['forks', 'threads'] as const;
export type PoolName = (typeof poolNames)[number];

type VitestNode = typeof import('vitest/node');

export interface VitestLane {
  readonly stockPool: PoolRunnerInitializer;
  readonly project: TestProject;
  readonly run: (spec: string, round?: number) => Promise<SpecRun>;
}

export async function openLane(
  context: Pick<TestContext, 'after'>,
  { root = fixtureRoot, ...settings }: InlineConfig,
): Promise<VitestLane> {
  const cacheDir = mkdtempSync(join(tmpdir(), 'tsmutant-vite-'));
  const vitestNode: VitestNode = await import(
    pathToFileURL(join(vitestDirectory(root), 'dist/node.js')).href
  );
  const vitest = await vitestNode.createVitest(
    'test',
    {
      root,
      ...(root === fixtureRoot && { config: false }),
      watch: false,
      reporters: [{}],
      cache: false,
      maxWorkers: 1,
      update: 'none',
      provide: { round: 1 },
      server: { deps: { external: [/\/kept-worker\/packages\//] } },
      ...settings,
    },
    { cacheDir },
  );
  const project = vitest.getRootProject();
  context.after(async () => {
    await vitest.close();
    rmSync(cacheDir, { recursive: true, force: true });
    process.exitCode = 0;
  });
  return {
    project,
    stockPool: projectPool(vitestNode, project)!,
    run(spec, round = 1) {
      project.provide('round', round);
      return runSpec(project.createSpecification(resolve(root, spec)));
    },
  };
}

export interface KeptLane extends VitestLane {
  readonly worker: KeptWorker;
  readonly choice: PoolChoice;
}

export async function openKeptLane(
  context: Pick<TestContext, 'after'>,
  settings: InlineConfig,
  life: Partial<WorkerLife> = {},
): Promise<KeptLane> {
  const lane = await openLane(context, settings);
  const choice = await choosePool(lane.project, lane.stockPool, life);
  if (choice.kind !== 'kept') throw new Error(choice.reason);
  return { ...lane, choice, worker: choice.worker };
}

export function observe(run: SpecRun): object {
  const unhandled = run.unhandledErrors.map((error) => Reflect.get(Object(error), 'message'));
  if (run.kind === 'interrupted') return { kind: run.kind, cause: run.cause, unhandled };
  const { testModule } = run;
  return {
    state: testModule.state(),
    loadErrors: testModule.errors().map(({ message }) => message),
    tests: [...testModule.children.allTests()].map((test) => ({
      name: test.fullName,
      state: test.result().state,
      errors: test.result().errors?.map(({ message }) => message),
      meta: test.meta(),
    })),
    unhandled,
  };
}
