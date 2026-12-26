import { deepEqual, equal, match, rejects } from 'node:assert/strict';
import { test } from 'node:test';

import type { PoolOptions, PoolWorker, Vitest } from 'vitest/node';

import { KeptWorker } from '../stock/pool/kept-worker.ts';

type Message = Record<string, any>;
type Listener = (value: unknown) => void;

const settled = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));

const request = (type: string): never =>
  ({
    __vitest_worker_request__: true,
    type,
    context: { pool: 'kept', config: { isolate: false } },
  }) as never;
const answer = (type: string): Message => ({ __vitest_worker_response__: true, type });

function scriptedPool(name = 'scripted') {
  const workers: {
    sent: Message[];
    stops: number;
    emit: (event: string, value?: unknown) => void;
  }[] = [];
  const kept = new KeptWorker(
    { onClose() {}, onCancel: () => () => {} } as unknown as Vitest,
    {
      name,
      createPoolWorker(): PoolWorker {
        const listeners = new Map<string, Listener>();
        const worker = {
          sent: [] as Message[],
          stops: 0,
          emit: (event: string, value?: unknown) => listeners.get(event)?.(value),
        };
        return {
          name: 'scripted',
          start: async () => void workers.push(worker),
          stop: async () => void (worker.stops += 1),
          send: (message) => void worker.sent.push(message),
          on: (event, listener) => void listeners.set(event, listener),
          off() {},
          deserialize: (message) => JSON.parse(String(message)),
        };
      },
    },
    { maxRuns: 10, renewalLimitMs: 50 },
  );
  const openSeat = (environment = 'node') => {
    const received: Message[] = [];
    const seat = kept.createPoolWorker({
      project: { name: '' },
      environment: { name: environment, options: null },
      env: {},
      execArgv: [],
    } as unknown as PoolOptions);
    seat.on('message', (message) => received.push(seat.deserialize(message) as Message));
    return { seat, received };
  };
  const reply = (message: Message): void =>
    workers.at(-1)!.emit('message', JSON.stringify(message));
  return { kept, workers, openSeat, reply };
}

async function startedSeat(name?: string) {
  const pool = scriptedPool(name);
  const owner = pool.openSeat();
  await owner.seat.start();
  owner.seat.send(request('start'));
  pool.reply(answer('started'));
  return { ...pool, ...owner };
}

test('2 runs use one worker that gets one start and no stop', async () => {
  const { kept, workers, openSeat, reply, seat, received } = await startedSeat();
  seat.send(request('run'));
  reply(answer('testfileFinished'));
  seat.send(request('stop'));
  await seat.stop();
  await settled();
  deepEqual(
    received.map(({ type }) => type),
    ['started', 'testfileFinished', 'stopped'],
  );

  const next = openSeat();
  await next.seat.start();
  next.seat.send(request('start'));
  next.seat.send(request('run'));
  reply(answer('testfileFinished'));
  await settled();
  deepEqual(
    next.received.map(({ type }) => type),
    ['started', 'testfileFinished'],
  );
  equal(workers.length, 1);
  deepEqual(
    workers[0]!.sent.map(({ type }) => type),
    ['start', 'run', 'run'],
  );
  deepEqual(workers[0]!.sent[2]!['context'].config, { isolate: true });
  equal(kept.state.kind, 'idle');
});

test('a second run at the same time is refused, and the first run ends', async () => {
  const { kept, openSeat, reply, seat, received } = await startedSeat();
  seat.send(request('run'));
  await rejects(openSeat().seat.start(), { name: 'IllegalWorkerStep' });
  reply(answer('testfileFinished'));
  await settled();
  equal(received.at(-1)!['error'], undefined);
  equal(kept.state.kind, 'idle');
});

const illegalSteps: Readonly<
  Record<string, (pool: Awaited<ReturnType<typeof startedSeat>>) => void>
> = {
  'an end with no run': ({ reply }) => reply(answer('testfileFinished')),
  'a second answer to the start': ({ seat, reply }) => {
    seat.send(request('run'));
    reply(answer('started'));
  },
  'a stop that nobody requested': ({ reply }) => reply(answer('stopped')),
  'an unknown request': ({ seat }) => seat.send(request('reload')),
  'a run before the last run ended': ({ seat }) => {
    seat.send(request('run'));
    seat.send(request('run'));
  },
  'a message that is not readable': ({ workers }) => workers[0]!.emit('message', '{'),
};

for (const [step, take] of Object.entries(illegalSteps)) {
  test(`${step} stops the worker and refuses each later run`, async () => {
    const pool = await startedSeat();
    take(pool);
    await settled();
    equal(pool.kept.state.kind, 'failed');
    equal(pool.workers[0]!.stops, 1);
    await rejects(pool.openSeat().seat.start());
  });
}

test('a run that loses its worker ends with an error', async () => {
  const { workers, seat, received, kept } = await startedSeat();
  seat.send(request('run'));
  workers[0]!.emit('exit');
  await settled();
  equal(received.at(-1)!['type'], 'testfileFinished');
  match(received.at(-1)!['error'].message, /exited/);
  equal(kept.state.kind, 'absent');
  equal(workers[0]!.stops, 0);
});

test('a kill during the start ends the start with an error', async () => {
  const { kept, openSeat } = scriptedPool();
  const { seat, received } = openSeat();
  await seat.start();
  seat.send(request('start'));
  await kept.kill();
  await settled();
  equal(received[0]!['type'], 'started');
  match(received[0]!['error'].message, /killed/);
  equal(kept.state.kind, 'absent');
});

test('a worker with an unknown environment is used for one run, with a reason', async () => {
  const { kept, workers, openSeat, reply } = scriptedPool();
  for (const count of [1, 2]) {
    const { seat } = openSeat('custom');
    await seat.start();
    seat.send(request('start'));
    reply(answer('started'));
    seat.send(request('run'));
    reply(answer('testfileFinished'));
    await settled();
    equal(workers.length, count);
    equal(kept.state.kind, 'absent');
  }
  deepEqual(kept.newWorkerReasons, [
    'the environment custom cannot be made again in the pool scripted',
  ]);
});

test('a worker that does not answer the stop is replaced for the next run', { timeout: 5000 }, async () => {
  const { workers, openSeat, reply, seat, received } = await startedSeat('forks');
  seat.send(request('run'));
  reply(answer('testfileFinished'));
  seat.send(request('stop'));
  await openSeat().seat.start();
  await settled();
  deepEqual([workers.length, workers[0]!.stops], [2, 1]);
  deepEqual(received.at(-1), answer('stopped'));
});
