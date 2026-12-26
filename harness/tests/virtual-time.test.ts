import { deepEqual, equal, match, ok } from 'node:assert/strict';
import { test } from 'node:test';

import { specModule, startFixture } from './fixture-project.ts';

const passed = { kind: 'passed' } as const;
const clean = { kind: 'clean' } as const;
const node = `const node = (name) => process.getBuiltinModule('node:' + name);
  const sleep = (delay) => new Promise((done) => setTimeout(done, delay));`;

test('a sleep of 3.5 seconds ends at once and each clock shows 3.5 seconds', async (context) => {
  const clocks = {
    'Date.now': 'Date.now()',
    'new Date': 'new Date().getTime()',
    'Date as a function': 'Date.parse(Date())',
    'performance.now': 'performance.now()',
    'perf_hooks.performance.now': `node('perf_hooks').performance.now()`,
    'process.hrtime.bigint': 'Number(process.hrtime.bigint()) / 1e6',
    'process.hrtime': '((time) => time[0] * 1e3 + time[1] / 1e6)(process.hrtime())',
  };
  const { evidence, client } = await startFixture(context, {
    'clocks.spec.ts': specModule(`${node}
      const clocks = { ${Object.entries(clocks).map(([name, read]) => `'${name}': () => ${read}`).join()} };
      const readAll = () => Object.entries(clocks).map(([name, read]) => [name, read()]);
      it('sleeps', async () => {
        const start = readAll();
        const startTime = process.hrtime();
        await sleep(3500);
        const [seconds, nanoseconds] = process.hrtime(startTime);
        expect([seconds, Math.floor(nanoseconds / 5e8)]).toEqual([3, 1]);
        const end = Object.fromEntries(readAll());
        const wrong = start
          .map(([name, before]) => [name, end[name] - before])
          .filter(([name, elapsed]) => !(elapsed >= (name === 'Date as a function' ? 3000 : 3500) && elapsed < 4001));
        expect(wrong).toEqual([]);
      });`),
  });

  const reply = await evidence('clocks.spec.ts', 1);
  deepEqual(reply.outcome, passed);
  ok(reply.wallMs < 1000, `took ${reply.wallMs} ms`);
  const { outcome } = await client.baseline(0);
  ok(outcome.kind === 'completed' && outcome.tests[0]?.outcome === 'passed');
});

test('each way to sleep ends at once', async (context) => {
  const sleeps = {
    timeout: 'await new Promise((done) => setTimeout(done, 4000))',
    'timeout of node:timers': `await new Promise((done) => node('timers').setTimeout(done, 4000))`,
    'imported timeout': `const { setTimeout } = await __vite_ssr_import__('node:timers'); await new Promise((done) => setTimeout(done, 4000))`,
    'timeout without reference': 'await new Promise((done) => setTimeout(done, 4000).unref())',
    'promisified timeout': `equal(await node('util').promisify(setTimeout)(4000, 'value'), 'value')`,
    'timeout of node:timers/promises': `equal(await node('timers/promises').setTimeout(4000, 'value'), 'value')`,
    'scheduler.wait': `await node('timers/promises').scheduler.wait(4000)`,
    'intervals of node:timers/promises': `let count = 0;
      for await (const value of node('timers/promises').setInterval(1000, 'tick')) {
        equal(value, 'tick');
        if (++count === 4) break;
      }`,
    'abort signal': `const signal = AbortSignal.timeout(4000);
      await new Promise((done) => signal.addEventListener('abort', done));
      equal(signal.reason.name, 'TimeoutError')`,
    'vi.waitFor': `const start = Date.now();
      await vi.waitFor(() => { if (Date.now() - start < 4000) throw new Error('too early'); }, 4500)`,
  };
  const { evidence } = await startFixture(context, {
    'sleeps.spec.ts': specModule(`${node}
      const equal = (left, right) => expect(left).toBe(right);
      ${Object.entries(sleeps).map(([name, body]) => `it('${name}', async () => {
        const startTime = performance.now();
        ${body};
        expect(performance.now() - startTime).toBeGreaterThanOrEqual(4000);
      });`).join('\n')}`, ['node:timers']),
  });
  const reply = await evidence('sleeps.spec.ts', 1);
  deepEqual([reply.outcome, reply.process], [passed, clean]);
  ok(reply.wallMs < 2000, `took ${reply.wallMs} ms`);
});

test('timers fire by due time and then by start order, with microtasks between them', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'order.spec.ts': specModule(`${node}
      it('waits', async () => {
        const timer = (name, delay) => setTimeout((value) => {
          trace(value);
          Promise.resolve().then(() => trace(value + ' microtask'));
          process.nextTick(() => trace(value + ' tick'));
        }, delay, name);
        timer('late', 900);
        timer('first', 300);
        timer('second', 300);
        timer('early', 100);
        clearTimeout(timer('cleared', 200));
        clearTimeout(+timer('cleared by number', 200));
        const refreshed = timer('refreshed', 150);
        await sleep(100);
        refreshed.refresh();
        await sleep(1000);
      });`),
  });
  deepEqual((await evidence('order.spec.ts', 1)).outcome, passed);
  deepEqual(
    trace(),
    ['early', 'refreshed', 'first', 'second', 'late'].flatMap((name) => [name, `${name} tick`, `${name} microtask`]),
  );
});

test('an interval repeats until it is cleared and keeps its context', async (context) => {
  const { evidence } = await startFixture(context, {
    'interval.spec.ts': specModule(`${node}
      it('repeats', async () => {
        const storage = new (node('async_hooks').AsyncLocalStorage)();
        const seen = [];
        storage.run('context', () => {
          const interval = setInterval(function (value) {
            seen.push([value, storage.getStore(), this === interval]);
            if (seen.length === 3) clearInterval(interval);
          }, 1000, 'value');
        });
        await sleep(2500);
        expect(seen.length).toBe(2);
        await sleep(2000);
        expect(seen).toEqual(Array(3).fill(['value', 'context', true]));
      });`),
  });
  const reply = await evidence('interval.spec.ts', 1);
  deepEqual(reply.outcome, passed);
  ok(reply.wallMs < 1000);
});

test('a timer does not pass other work that is pending', async (context) => {
  const works = {
    file: `node('fs/promises').readFile(process.execPath)`,
    'child process': `new Promise((done) => node('child_process').spawn('sleep', ['0.1']).on('exit', done))`,
    thread: `new Promise((done) => new (node('worker_threads').Worker)('', { eval: true }).on('exit', done))`,
    socket: `new Promise((done, fail) => {
      const server = node('net').createServer((socket) => setTimeout(() => socket.end(), 20)).listen(0, '127.0.0.1', () => {
        node('net').connect(server.address().port, '127.0.0.1').on('close', () => server.close(done)).resume();
      });
    })`,
    'shared memory': 'Atomics.waitAsync(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 100).value',
  };
  for (const [name, work] of Object.entries(works)) {
    const { evidence } = await startFixture(context, {
      'race.spec.ts': specModule(`${node}
        it('ends first', async () => {
          const winner = await Promise.race([sleep(4900).then(() => 'timer'), ${work}.then(() => 'work')]);
          expect(winner).toBe('work');
        }, 0);`),
    });
    deepEqual((await evidence('race.spec.ts', 1, { wallClockLimitMs: 20_000 })).outcome, passed, name);
  }
});

test('a timer beside pending work fires when real time reaches it', async (context) => {
  const { evidence } = await startFixture(context, {
    'server.spec.ts': specModule(`${node}
      it('waits', async () => {
        const server = node('net').createServer();
        await new Promise((done) => server.listen(0, '127.0.0.1', done));
        await sleep(200);
        await new Promise((done) => server.close(done));
      });`),
  });
  const reply = await evidence('server.spec.ts', 1);
  deepEqual(reply.outcome, passed);
  ok(reply.wallMs >= 200, `took ${reply.wallMs} ms`);
});

test('a finished stream does not count as pending work', async (context) => {
  const { evidence } = await startFixture(context, {
    'stream.spec.ts': specModule(`${node}
      it('sleeps after a stream', async () => {
        await node('stream').Readable.from(['a']).toArray();
        await sleep(3000);
      });`),
  });
  const reply = await evidence('stream.spec.ts', 1);
  deepEqual(reply.outcome, passed);
  ok(reply.wallMs < 1000, `took ${reply.wallMs} ms`);
});

test('a clock that the harness does not move keeps real time for the rest of the run', async (context) => {
  const { evidence } = await startFixture(context, {
    'timerify.spec.ts': specModule(`${node}
      it('measures', async () => {
        const entry = new Promise((done) => {
          new (node('perf_hooks').PerformanceObserver)((list) => done(list.getEntries()[0])).observe({ type: 'function' });
        });
        await performance.timerify(() => sleep(200))();
        expect((await entry).duration).toBeGreaterThanOrEqual(199);
      });`),
    'next.spec.ts': specModule(`${node} it('sleeps', () => sleep(4000));`),
  });
  deepEqual((await evidence('timerify.spec.ts', 1)).outcome, passed);
  ok((await evidence('next.spec.ts', 1)).wallMs < 1000);
});

test('a test and each hook over its deadline fail with the stock message', async (context) => {
  const { evidence } = await startFixture(context, {
    'test.spec.ts': specModule(`${node} it('sleeps', () => sleep(6000));`),
    'before.spec.ts': specModule(`${node} beforeEach(() => sleep(11000)); it('a', () => {});`),
    'all.spec.ts': specModule(`${node} beforeAll(() => sleep(11000)); it('a', () => {});`),
    'cleanup.spec.ts': specModule(`${node} beforeEach(() => () => sleep(11000)); it('a', () => {});`),
    'within.spec.ts': specModule(`${node} beforeAll(() => sleep(9000)); it('a', () => sleep(4900));`),
  });
  for (const [spec, message] of [
    ['test.spec.ts', /^Error: Test timed out in 5000ms\.\nIf this is a long-running test, .*testTimeout/],
    ['before.spec.ts', /^Error: Hook timed out in 10000ms\./],
    ['all.spec.ts', /^Error: Hook timed out in 10000ms\./],
    ['cleanup.spec.ts', /^Error: Hook timed out in 10000ms\./],
  ] as const) {
    const reply = await evidence(spec, 1);
    ok(reply.outcome.kind === 'failed', spec);
    match(reply.outcome.message, message);
    ok(reply.wallMs < 1000, `${spec} took ${reply.wallMs} ms`);
  }
  deepEqual((await evidence('within.spec.ts', 1)).outcome, passed);
});

test('fake timers and a mocked date work on top of the virtual clock', async (context) => {
  const { evidence } = await startFixture(context, {
    'fake.spec.ts': specModule(`${node}
      it('moves only when told, then gives the clock back', async () => {
        const before = Date.now();
        vi.useFakeTimers({ now: 0 });
        const done = vi.fn();
        setTimeout(done, 1000);
        const signal = new Promise((resolve) => setTimeout(resolve, 1500));
        await vi.advanceTimersByTimeAsync(999);
        expect([Date.now(), new Date().getTime(), done.mock.calls.length]).toEqual([999, 999, 0]);
        await vi.advanceTimersByTimeAsync(501);
        await signal;
        expect(done).toHaveBeenCalledTimes(1);
        vi.setSystemTime(5);
        expect(Date.now()).toBe(5);
        vi.useRealTimers();
        await sleep(2000);
        expect(Date.now() - before).toBeGreaterThanOrEqual(2000);
        expect(Date.now() - before).toBeLessThan(3000);
      });
      it('mocks the date alone', async () => {
        vi.setSystemTime(new Date(1000));
        await sleep(2000);
        expect([Date.now(), new Date().getTime()]).toEqual([1000, 1000]);
        vi.useRealTimers();
        expect(Date.now()).toBeGreaterThan(1e12);
      });`),
  });
  const reply = await evidence('fake.spec.ts', 1);
  deepEqual([reply.outcome, reply.process], [passed, clean]);
});

test('a date keeps its identity', async (context) => {
  const { evidence } = await startFixture(context, {
    'date.spec.ts': specModule(`it('is a date', () => {
      class Day extends Date {}
      const clone = structuredClone(new Date(7));
      expect([clone.constructor === Date, clone instanceof Date, clone.getTime()]).toEqual([true, true, 7]);
      expect([new Day(3) instanceof Day, new Day(3).getTime(), new Date(2020, 1, 2).getMonth()]).toEqual([true, 3, 1]);
      expect([typeof Date(), Date.name, Date.length, Date.UTC(1970, 0, 1)]).toEqual(['string', 'Date', 7, 0]);
    });`),
  });
  deepEqual((await evidence('date.spec.ts', 1)).outcome, passed);
});

test('a sleep and a timer at module level use the virtual clock', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'load.spec.ts': specModule(`${node}
      setTimeout(() => trace('timer'), 3000);
      await sleep(2000);
      trace('loaded');
      it('waits', async () => { await sleep(2000); trace('test'); });`),
  });
  const reply = await evidence('load.spec.ts', 1);
  deepEqual(reply.outcome, passed);
  deepEqual(trace(), ['loaded', 'timer', 'test']);
  ok(reply.wallMs < 1000);
});

test('timers that a test leaves behind do not fire after the last test', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'leave.spec.ts': specModule(`it('ends', async () => {
      setTimeout(() => { trace('late'); throw new Error('late'); }, 10);
    });`),
    'next.spec.ts': specModule(`${node} it('sleeps', () => sleep(1000));`),
  });
  const reply = await evidence('leave.spec.ts', 1);
  deepEqual([reply.outcome, reply.process], [passed, clean]);
  deepEqual((await evidence('next.spec.ts', 1)).outcome, passed);
  deepEqual(trace(), []);
});

test('an error in a timer fails the run', async (context) => {
  const { evidence } = await startFixture(context, {
    'throw.spec.ts': specModule(`${node} it('sleeps', async () => {
      setTimeout(() => { throw new Error('in a timer'); }, 10);
      await sleep(1000);
    });`),
  });
  const { outcome } = await evidence('throw.spec.ts', 1);
  ok(outcome.kind === 'failed');
  equal(outcome.message, 'Unhandled error: Error: in a timer');
});

test('a sleep refuses the same input as stock node and stops on abort', async (context) => {
  const { evidence } = await startFixture(context, {
    'abort.spec.ts': specModule(`${node}
      const { setTimeout: wait, setInterval: ticks } = node('timers/promises');
      it('rejects', async () => {
        const controller = new AbortController();
        setTimeout(() => controller.abort('why'), 1000);
        const start = Date.now();
        await expect(wait(4000, 0, controller)).rejects.toMatchObject({ name: 'AbortError', code: 'ABORT_ERR', cause: 'why' });
        expect(Date.now() - start).toBeLessThan(2000);
        await expect(wait(4000, 0, controller)).rejects.toMatchObject({ name: 'AbortError' });
        await expect(ticks(4000, 0, controller).next()).rejects.toMatchObject({ name: 'AbortError' });
        await expect(wait('4000')).rejects.toMatchObject({ code: 'ERR_INVALID_ARG_TYPE' });
        await expect(wait(1, 0, { signal: 1 })).rejects.toMatchObject({ code: 'ERR_INVALID_ARG_TYPE' });
        expect(() => setTimeout('code')).toThrow(expect.objectContaining({ code: 'ERR_INVALID_ARG_TYPE' }));
        expect(() => AbortSignal.timeout(-1)).toThrow(expect.objectContaining({ code: 'ERR_OUT_OF_RANGE' }));
      });`),
  });
  deepEqual((await evidence('abort.spec.ts', 1)).outcome, passed);
});

test('hidden native work that a test leaves behind makes the process dirty', async (context) => {
  const { evidence } = await startFixture(context, {
    'left.spec.ts': specModule(`it('leaves a wait', () => {
      Atomics.waitAsync(new Int32Array(new SharedArrayBuffer(4)), 0, 0);
    });`),
  });
  const { outcome, process } = await evidence('left.spec.ts', 1);
  deepEqual([outcome, process], [
    passed,
    { kind: 'dirty', reasons: ['hidden native work is still pending'] },
  ]);
});

test('a refused WebAssembly compile fails the run only when the test does not handle it', async (context) => {
  const { evidence } = await startFixture(context, {
    'handled.spec.ts': specModule(`it('refuses', async () => {
      await expect(WebAssembly.compile(Uint8Array.of(1))).rejects.toThrow(WebAssembly.CompileError);
    });`),
    'unhandled.spec.ts': specModule(`${node} it('refuses', async () => {
      WebAssembly.compile(Uint8Array.of(1));
      await sleep(1000);
    });`),
  });
  deepEqual((await evidence('handled.spec.ts', 1)).outcome, passed);
  equal((await evidence('unhandled.spec.ts', 1)).outcome.kind, 'failed');
});

test('a hook over its deadline aborts the signal of its test', async (context) => {
  const hang = '() => new Promise(() => {})';
  const { client, trace } = await startFixture(context, {
    'signal.spec.ts': specModule(`
      const traceAbort = ({ signal }) => signal.addEventListener('abort', () => trace(signal.reason.message.split('.')[0]));
      describe('before', () => { beforeEach(traceAbort); beforeEach(${hang}, 50); it('a', () => {}); });
      describe('after', () => { afterEach(${hang}, 60); it('a', traceAbort); });
      it('finished', (context) => { traceAbort(context); context.onTestFinished(${hang}, 70); });
      it('in time', (context) => { traceAbort(context); context.onTestFinished(() => {}, 80); });`),
  });
  await client.baseline(0);
  deepEqual(trace(), [50, 60, 70].map((limitMs) => `Hook timed out in ${limitMs}ms`));
});
