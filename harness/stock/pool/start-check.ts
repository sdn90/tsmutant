import { dirname, join } from 'node:path';
import { isDeepStrictEqual } from 'node:util';

import type { ProvidedContext } from 'vitest';
import type { TestProject } from 'vitest/node';

import { object } from '../../parse.ts';
import type { KeptWorker } from './kept-worker.ts';
import { runSpec } from './spec-run.ts';
import { workerReuse } from './worker-reuse.ts';

const probe = join(import.meta.dirname, 'probe/start-check.spec.ts');
const stuckAfterKillMs = 5000;

export type StartCheck =
  | { readonly kind: 'equal' }
  | { readonly kind: 'different'; readonly reason: string }
  | { readonly kind: 'stuck'; readonly reason: string };

interface ProbeRun {
  readonly state: object;
  readonly tests: readonly object[];
}

class ProbeFailure extends Error {
  override name = 'ProbeFailure';
}

class ProbeStuck extends Error {
  override name = 'ProbeStuck';
}

function describe(errors: readonly unknown[]): string {
  const messages = errors.map((error) => {
    const { message, cause } = object(error, 'an unhandled error');
    return cause === undefined ? String(message) : `${message} (${describe([cause])})`;
  });
  return messages.join('; ') || 'no error';
}

async function endsWithin(work: Promise<unknown>, limitMs: number): Promise<boolean> {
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

async function runProbe(
  project: TestProject,
  provided: ProvidedContext['tsmutantStartCheck'],
  limitMs: number,
  interrupt: () => Promise<unknown>,
): Promise<ProbeRun> {
  const { pool } = project.config;
  project.provide('tsmutantStartCheck', provided);
  const running = runSpec(project.createSpecification(probe));
  if (!(await endsWithin(running, limitMs))) {
    void interrupt();
    if (!(await endsWithin(running, stuckAfterKillMs))) {
      throw new ProbeStuck(`vitest did not end a run in ${pool} after its worker was killed`);
    }
    throw new ProbeFailure(`no result from ${pool} in ${limitMs} ms`);
  }
  const run = await running;
  if (run.kind === 'interrupted' || run.unhandledErrors.length > 0) {
    throw new ProbeFailure(`${pool} gave ${run.kind} with ${describe(run.unhandledErrors)}`);
  }
  const tests = [...run.testModule.children.allTests()];
  const report = tests
    .map((test) => test.meta().tsmutantStartCheck)
    .find((meta) => meta !== undefined);
  return {
    state: object(report, 'the report of the start check'),
    tests: tests.map((test) => ({
      name: test.fullName,
      state: test.result().state,
      errors: test.result().errors?.map(({ message }) => message),
    })),
  };
}

async function compareWithNewWorker(
  project: TestProject,
  kept: KeptWorker,
  limitMs: number,
): Promise<StartCheck> {
  const { vitest } = project;
  project.vite.config.server.fs.allow.push(dirname(probe));
  const reuse = workerReuse(project.config.pool, project.config.environment);
  if (reuse.kind === 'new worker for each run') return { kind: 'different', reason: reuse.reason };
  const isRenewed = reuse.kind === 'renewed for each run';
  const inStock = (value: number): Promise<ProbeRun> =>
    runProbe(project, { value, isRenewed }, limitMs, async () => {
      void vitest.cancelCurrentRun('keyboard-input');
      await vitest.cancelCurrentRun('keyboard-input');
    });
  const expected = [await inStock(2), await inStock(3)] as const;
  if (isDeepStrictEqual(expected[0], expected[1])) {
    return {
      kind: 'different',
      reason: 'the stock pool gives the same result for 2 provided values',
    };
  }
  Object.assign(project.config, { pool: kept.name, poolRunner: kept });
  const inKept = (value: number): Promise<ProbeRun> =>
    runProbe(project, { value, isRenewed }, limitMs, () => kept.kill());
  for (const [index, value] of [2, 3, 2].entries()) {
    const name = `run ${index + 1} in the kept worker`;
    const run = await inKept(value);
    const wanted = expected[index % 2];
    if (!isDeepStrictEqual(run, wanted)) {
      return {
        kind: 'different',
        reason: `${name} gave ${JSON.stringify(run)}, a new worker gave ${JSON.stringify(wanted)}`,
      };
    }
    if (kept.runsOfWorker !== index + 1) {
      const causes = kept.newWorkerReasons.map((cause) => `: ${cause}`).join('');
      return { kind: 'different', reason: `${name} had another worker${causes}` };
    }
  }
  return { kind: 'equal' };
}

export async function checkKeptWorker(
  project: TestProject,
  kept: KeptWorker,
  limitMs: number,
): Promise<StartCheck> {
  try {
    return await compareWithNewWorker(project, kept, limitMs);
  } catch (error) {
    const kind = error instanceof ProbeStuck ? 'stuck' : 'different';
    return { kind, reason: error instanceof Error ? error.message : String(error) };
  }
}
