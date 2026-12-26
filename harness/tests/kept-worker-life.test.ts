import { deepEqual, equal, ok } from 'node:assert/strict';
import { test } from 'node:test';

import { defaultWorkerLife } from '../stock/pool/kept-worker.ts';
import type { SpecRun } from '../stock/pool/spec-run.ts';
import { observe, openKeptLane, poolNames } from './kept-vitest.ts';

const startCheckRuns = 3;

const pause = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

function reported(run: SpecRun): Record<string, unknown> {
  if (run.kind !== 'finished') throw new Error(run.kind);
  return { ...[...run.testModule.children.allTests()][0]!.meta() };
}

for (const pool of poolNames) {
  test(`${pool}: isolate false is overridden, and modules load again`, async (context) => {
    const { run, choice } = await openKeptLane(context, { pool, isolate: false });
    deepEqual(choice.kind === 'kept' && choice.overriddenSettings, ['isolate']);
    equal(reported(await run('loads.spec.ts', 1))['roundAtLoad'], 1);
    const second = reported(await run('loads.spec.ts', 2));
    deepEqual([second['roundAtLoad'], second['evaluations']], [2, 2]);
  });

  test(`${pool}: a new worker starts after the set number of runs`, async (context) => {
    const { run } = await openKeptLane(context, { pool }, { maxRuns: 4 });
    const evaluations: unknown[] = [];
    for (let round = 1; round <= 7; round++) {
      evaluations.push(reported(await run('loads.spec.ts', round))['evaluations']);
    }
    deepEqual(evaluations, [1, 1, 2, 3, 4, 1, 2]);
  });

  for (const [round, place] of [
    [2, 'a module load'],
    [3, 'a test'],
  ] as const) {
    test(`${pool}: one cancel ends an endless loop in ${place}`, async (context) => {
      const { run, project } = await openKeptLane(context, { pool }, { cancelGraceMs: 200 });
      const before = observe(await run('endless.spec.ts', 1));
      const blocked = run('endless.spec.ts', round);
      await pause(300);
      await project.vitest.cancelCurrentRun('keyboard-input');
      const interrupted = await blocked;
      deepEqual(
        [interrupted.kind, 'cause' in interrupted && interrupted.cause],
        ['interrupted', 'canceled'],
      );
      deepEqual(observe(await run('endless.spec.ts', 1)), before);
    });

    test(`${pool}: a kill ends an endless loop in ${place}`, async (context) => {
      const { run, worker } = await openKeptLane(context, { pool });
      const before = observe(await run('endless.spec.ts', 1));
      const blocked = run('endless.spec.ts', round);
      await pause(300);
      await worker.kill();
      equal((await blocked).kind, 'interrupted');
      deepEqual(observe(await run('endless.spec.ts', 1)), before);
    });
  }

  test(`${pool}: a run that is canceled between 2 tests has no result`, async (context) => {
    const { run, project } = await openKeptLane(context, { pool });
    await run('loads.spec.ts', 1);
    const slow = run('endless.spec.ts', 5);
    await pause(150);
    await project.vitest.cancelCurrentRun('keyboard-input');
    equal((await slow).kind, 'interrupted');
    equal(reported(await run('loads.spec.ts', 1))['evaluations'], 1);
  });

  test(`${pool}: a worker that is retired during a run ends after that run`, async (context) => {
    const { run, worker } = await openKeptLane(context, { pool });
    await run('loads.spec.ts', 1);
    const last = run('loads.spec.ts', 2);
    while (worker.state.kind !== 'running') await pause(0);
    worker.retire();
    equal(reported(await last)['evaluations'], 2);
    equal(reported(await run('loads.spec.ts', 3))['evaluations'], 1);
  });

  test(
    `${pool}: a worker that acts between 2 runs is replaced`,
    { timeout: 30_000 },
    async (context) => {
      const { run } = await openKeptLane(context, { pool });
      await run('loads.spec.ts', 1);
      await run('late.spec.ts', 1);
      await pause(150);
      equal(reported(await run('loads.spec.ts', 1))['evaluations'], 1);
    },
  );
}

test('forks: a process that ends in a test gives no result, and the next run works', async (context) => {
  const { run } = await openKeptLane(context, { pool: 'forks' });
  const before = observe(await run('endless.spec.ts', 1));
  equal((await run('endless.spec.ts', 4)).kind, 'interrupted');
  deepEqual(observe(await run('endless.spec.ts', 1)), before);
});

test('memory stays bounded over 2,000 runs', async (context) => {
  const { run } = await openKeptLane(context, { pool: 'forks' });
  const memory: number[] = [];
  let workers = 0;
  for (let round = 1; round <= 2000; round++) {
    const { evaluations, rssMb } = reported(await run('loads.spec.ts', round));
    memory.push(Number(rssMb));
    if (evaluations === 1) workers += 1;
  }
  context.diagnostic(`${workers} workers, at most ${Math.max(...memory)} MB`);
  equal(workers, Math.ceil((startCheckRuns + 2000) / defaultWorkerLife.maxRuns));
  ok(Math.max(...memory) < 500);
});

test('a kept worker does not keep the pages of its earlier runs', async (context) => {
  const { run, worker } = await openKeptLane(context, {
    pool: 'forks',
    environment: 'jsdom',
    globals: true,
    execArgv: ['--no-experimental-webstorage', '--max-old-space-size=160'],
  });
  for (let round = 1; round <= 60; round++) {
    equal((await run('holds-page.spec.ts', 1)).kind, 'finished');
  }
  equal(worker.runsOfWorker, startCheckRuns + 60);
});
