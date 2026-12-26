import type { PoolRunnerInitializer, TestProject } from 'vitest/node';

import { KeptWorker } from './kept-worker.ts';
import type { WorkerLife } from './kept-worker.ts';
import { checkKeptWorker } from './start-check.ts';

type PoolWorkerConstructor = new (options: Parameters<PoolRunnerInitializer['createPoolWorker']>[0]) => ReturnType<PoolRunnerInitializer['createPoolWorker']>;

type VitestNode = Pick<typeof import('vitest/node'), 'ForksPoolWorker' | 'ThreadsPoolWorker'> & {
  readonly VmForksPoolWorker?: PoolWorkerConstructor;
};

export type PoolChoice =
  | {
      readonly kind: 'kept';
      readonly worker: KeptWorker;
      readonly overriddenSettings: readonly 'isolate'[];
    }
  | { readonly kind: 'stock'; readonly reason: string; readonly vitest: 'usable' | 'stuck' };

export function projectPool(
  { ForksPoolWorker, ThreadsPoolWorker, VmForksPoolWorker }: VitestNode,
  { config }: TestProject,
): PoolRunnerInitializer | undefined {
  switch (config.pool) {
    case 'forks':
      return { name: 'forks', createPoolWorker: (options) => new ForksPoolWorker(options) };
    case 'threads':
      return { name: 'threads', createPoolWorker: (options) => new ThreadsPoolWorker(options) };
    case 'vmForks':
      return VmForksPoolWorker !== undefined
        ? { name: 'vmForks', createPoolWorker: (options) => new VmForksPoolWorker(options) }
        : undefined;
    default:
      return config.poolRunner?.name === config.pool ? config.poolRunner : undefined;
  }
}

export async function choosePool(
  project: TestProject,
  pool: PoolRunnerInitializer | undefined,
  { checkLimitMs = 30_000, ...life }: Partial<WorkerLife> & { readonly checkLimitMs?: number } = {},
): Promise<PoolChoice> {
  const { config } = project;
  if (pool === undefined) {
    return {
      kind: 'stock',
      reason: `the pool ${config.pool} cannot keep a worker`,
      vitest: 'usable',
    };
  }
  const stock = { pool: config.pool, poolRunner: config.poolRunner };
  const worker = new KeptWorker(project.vitest, pool, life);
  const check = await checkKeptWorker(project, worker, checkLimitMs);
  if (check.kind === 'equal') {
    return { kind: 'kept', worker, overriddenSettings: config.isolate ? [] : ['isolate'] };
  }
  await worker.kill();
  Object.assign(config, stock);
  return {
    kind: 'stock',
    reason: check.reason,
    vitest: check.kind === 'stuck' ? 'stuck' : 'usable',
  };
}
