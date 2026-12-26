import { deepEqual, equal, match } from 'node:assert/strict';
import { test } from 'node:test';

import { ForksPoolWorker } from 'vitest/node';
import type { PoolRunnerInitializer } from 'vitest/node';

import { choosePool } from '../stock/pool/choose-pool.ts';
import { observe, openLane } from './kept-vitest.ts';

type Message = Record<string, any>;
type Change = (message: Message) => Message | undefined;

const same: Change = (message) => message;

function changedForks(toWorker: Change, fromWorker: Change): PoolRunnerInitializer {
  return {
    name: 'forks',
    createPoolWorker(options) {
      const worker = new ForksPoolWorker(options);
      const send = worker.send.bind(worker);
      const on = worker.on.bind(worker);
      worker.send = (message) => {
        const changed = toWorker(message);
        if (changed !== undefined) send(changed as never);
      };
      worker.on = (event, listener) =>
        on(event, (value) => {
          const changed = event === 'message' ? fromWorker(value) : value;
          if (changed !== undefined) listener(changed);
        });
      return worker;
    },
  };
}

let firstContext: unknown;

const changes: Readonly<Record<string, readonly [Change, Change, RegExp]>> = {
  'does not answer the start': [
    (message) => (message['type'] === 'start' ? undefined : message),
    same,
    /no result from kept-forks/,
  ],
  'does not report the end of a run': [
    same,
    (message) => (message['type'] === 'testfileFinished' ? undefined : message),
    /no result from kept-forks/,
  ],
  'has another name for the end of a run': [
    same,
    (message) =>
      message['type'] === 'testfileFinished' ? { ...message, type: 'finished' } : message,
    /started or testfileFinished/,
  ],
  'reports an end before its start': [
    same,
    (message) =>
      message['type'] === 'started' ? { ...message, type: 'testfileFinished' } : message,
    /finished while starting/,
  ],
  'does not load modules again': [
    (message) =>
      message['type'] === 'run'
        ? {
            ...message,
            context: {
              ...message['context'],
              config: { ...message['context'].config, isolate: false },
            },
          }
        : message,
    same,
    /run 2 in the kept worker gave .*"uses":2/,
  ],
  'keeps the first provided value': [
    (message) => {
      if (message['type'] !== 'run') return message;
      firstContext ??= structuredClone(message['context'].providedContext);
      return { ...message, context: { ...message['context'], providedContext: firstContext } };
    },
    same,
    /run 2 in the kept worker gave/,
  ],
};

for (const [behavior, [toWorker, fromWorker, reason]] of Object.entries(changes)) {
  test(
    `a pool that ${behavior} falls back to the stock pool`,
    { timeout: 60_000 },
    async (context) => {
      const { project, run } = await openLane(context, { pool: 'forks' });
      const expected = observe(await run('basket.spec.ts', 1));
      const choice = await choosePool(project, changedForks(toWorker, fromWorker), {
        checkLimitMs: 4000,
      });
      equal(choice.kind, 'stock');
      if (choice.kind !== 'stock') return;
      match(choice.reason, reason);
      equal(choice.vitest, 'usable');
      equal(project.config.pool, 'forks');
      deepEqual(observe(await run('basket.spec.ts', 1)), expected);
    },
  );
}

test('a vitest that never ends a run is reported as stuck', async (context) => {
  const { project, stockPool } = await openLane(context, { pool: 'forks' });
  const { vitest } = project;
  const run = vitest.runTestSpecifications.bind(vitest);
  vitest.runTestSpecifications = (specifications) =>
    specifications[0]!.pool === 'forks' ? run(specifications) : new Promise(() => {});
  const choice = await choosePool(project, stockPool, { checkLimitMs: 2000 });
  deepEqual(choice.kind === 'stock' && choice.vitest, 'stuck');
});

test('a pool that tsmutant cannot wrap keeps the stock pool', async (context) => {
  const { project, stockPool } = await openLane(context, { pool: 'vmThreads' });
  const choice = await choosePool(project, stockPool);
  deepEqual(choice, {
    kind: 'stock',
    reason: 'the pool vmThreads cannot keep a worker',
    vitest: 'usable',
  });
});

test('an environment that tsmutant cannot make again keeps the stock pool', async (context) => {
  const { project, stockPool } = await openLane(context, {
    pool: 'forks',
    environment: './src/custom-environment.ts',
  });
  const choice = await choosePool(project, stockPool);
  deepEqual(choice, {
    kind: 'stock',
    reason: 'the environment ./src/custom-environment.ts cannot be made again in the pool forks',
    vitest: 'usable',
  });
});
