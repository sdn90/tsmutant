import { deepEqual, equal, match } from 'node:assert/strict';
import { test } from 'node:test';

import { compareRandomRuns } from './kept-comparison.ts';
import { observe, openKeptLane, openLane, poolNames } from './kept-vitest.ts';

const nodeSpecs = [
  'basket.spec.ts',
  'timers.spec.ts',
  'rates.spec.ts',
  'required-and-imported.spec.ts',
  'mock.spec.ts',
  'mock-factory.spec.ts',
  'automock.spec.ts',
  'snapshot.spec.ts',
  'concurrent.spec.ts',
  'leaves-state.spec.ts',
  'starts-processes.spec.ts',
];

const pageSpecs = {
  jsdom: ['jsdom-page.spec.ts', 'jsdom-react.spec.ts', 'late-page.spec.ts'],
  'happy-dom': ['happy-dom-page.spec.ts', 'happy-dom-react.spec.ts'],
};

for (const pool of poolNames) {
  test(`random runs in kept ${pool} equal new workers`, async (context) => {
    const { worker } = await compareRandomRuns(context, { pool }, nodeSpecs, 200);
    equal(worker.runsOfWorker, 203);
  });

  for (const [environment, specs] of Object.entries(pageSpecs)) {
    test(`random runs with ${environment} in kept ${pool} equal new workers`, async (context) => {
      const execArgv = pool === 'forks' ? ['--no-experimental-webstorage'] : [];
      const settings = { pool, environment, globals: true, execArgv };
      const { worker } = await compareRandomRuns(context, settings, specs, 60);
      equal(worker.runsOfWorker, 63);
      deepEqual(worker.newWorkerReasons, []);
    });
  }

  test(`random runs with changes of the environment in ${pool} equal new workers`, async (context) => {
    const specs = [...Object.values(pageSpecs).flat(), 'basket.spec.ts', 'leaves-state.spec.ts'];
    await compareRandomRuns(context, { pool, globals: true }, specs, 30);
  });

  test(`a test that ends the process in kept ${pool} does not end the worker`, async (context) => {
    const { run, worker } = await openKeptLane(context, { pool });
    const before = worker.runsOfWorker;
    for (let round = 1; round <= 3; round++) {
      equal((await run('leaves-state.spec.ts', round)).kind, 'finished');
    }
    equal(worker.runsOfWorker, before + 3);
  });

  test(`a run in ${pool} that cannot be undone gets a new worker with a reason`, async (context) => {
    const stock = await openLane(context, { pool });
    const kept = await openKeptLane(context, { pool });
    const expected = observe(await stock.run('stays.spec.ts'));
    for (let run = 0; run < 3; run++) {
      deepEqual(observe(await kept.run('stays.spec.ts')), expected);
    }
    match(kept.worker.newWorkerReasons.join(), /the global fixed/);
  });

  for (const [late, next] of [
    ['late-import.spec.ts', 'basket.spec.ts'],
    ['late-shared-import.spec.ts', 'rates.spec.ts'],
  ] as const) {
    test(`${pool}: an import of ${late} after its run does not block the next run`, { timeout: 60_000 }, async (context) => {
      const stock = await openLane(context, { pool });
      const kept = await openKeptLane(context, { pool });
      const expected = observe(await stock.run(next));
      for (let run = 0; run < 3; run++) {
        await kept.run(late);
        deepEqual({ ...observe(await kept.run(next)), unhandled: [] }, expected);
      }
    });
  }
}
