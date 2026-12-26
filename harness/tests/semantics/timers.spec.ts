import { appendFileSync } from 'node:fs';
import { AsyncLocalStorage, executionAsyncResource } from 'node:async_hooks';
import { scheduler, setInterval as ticksOf, setTimeout as sleep } from 'node:timers/promises';

import { afterAll, afterEach, beforeAll, beforeEach, describe, it, onTestFinished } from 'vitest';
import type { TestContext } from 'vitest';

const trace = (event: string): void => appendFileSync(process.env['TRACE_FILE']!, `timers ${event}\n`);
const block = (ms: number): unknown =>
  Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

async function microtasksUntil(promise: Promise<unknown>): Promise<number> {
  let isSettled = false;
  const settle = (): void => {
    isSettled = true;
  };
  promise.then(settle, settle);
  let count = 0;
  for (; !isSettled && count < 50; count += 1) await undefined;
  return count;
}

describe('overdue timers', () => {
  it('fire by delay, then by due time, with microtasks between them', async () => {
    const order: string[] = [];
    const start = (name: string, delay: number): unknown =>
      setTimeout(() => {
        order.push(name);
        process.nextTick(() => order.push(`${name} tick`));
        void Promise.resolve().then(() => order.push(`${name} microtask`));
        setImmediate(() => order.push(`${name} immediate`));
      }, delay);
    start('A 20', 20);
    start('B 60', 60);
    block(30);
    start('C 20', 20);
    start('D 70', 70);
    block(100);
    await sleep(100);
    trace(order.join(', '));
  });

  it('do not include a timer that an overdue timer starts', async () => {
    const order: string[] = [];
    setTimeout(() => {
      setImmediate(() => order.push('immediate'));
      setTimeout(() => order.push('nested'), 1);
      block(20);
    }, 10);
    setTimeout(() => order.push('second'), 15);
    block(50);
    await sleep(100);
    trace(order.join(', '));
  });

  it('stop when an earlier one clears them', async () => {
    const order: string[] = [];
    setTimeout(() => clearTimeout(second), 10);
    const second = setTimeout(() => order.push('second'), 20);
    setTimeout(() => order.push('third'), 30);
    block(60);
    await sleep(50);
    trace(order.join(', '));
  });
});

describe('an interval', () => {
  it('counts its delay from the start of the callback', async () => {
    let calls = 0;
    const interval = setInterval(() => {
      calls += 1;
      if (calls === 1) block(150);
    }, 200);
    await sleep(500);
    clearInterval(interval);
    trace(`interval ${calls}`);
  });

  it('gives the ticks that came before an abort, and then rejects', async () => {
    const controller = new AbortController();
    const ticks = ticksOf(200, 'tick', { signal: controller.signal });
    const seen: unknown[] = [(await ticks.next()).value];
    await sleep(500);
    controller.abort('why');
    await sleep(300);
    for (;;) {
      try {
        seen.push((await ticks.next()).value);
      } catch (error) {
        seen.push((error as Error).name, (error as Error).cause);
        break;
      }
    }
    trace(`ticks ${seen.join(', ')}`);
  });
});

describe('an aborted wait', () => {
  it('settles after the same number of microtasks as in node', async () => {
    const controller = new AbortController();
    const { signal } = controller;
    signal.addEventListener('abort', (event) => event.stopImmediatePropagation());
    const waits = [
      sleep(500, 0, { signal }),
      scheduler.wait(500, { signal }),
      ticksOf(500, 0, { signal }).next(),
    ];
    controller.abort('why');
    trace(`microtasks ${(await Promise.all(waits.map(microtasksUntil))).join(', ')}`);
    const again = [
      sleep(500, 0, { signal }),
      ticksOf(500, 0, { signal }).next(),
      sleep('500' as never),
    ];
    trace(`microtasks ${(await Promise.all(again.map(microtasksUntil))).join(', ')}`);
    const error = await sleep(1, 0, { signal }).catch((reason: Error) => reason);
    trace(`${String(error)} ${(error as Error).constructor.name} ${String((error as Error).cause)}`);
  });
});

describe('a timeout handle', () => {
  it('gets a new number and context when it starts again', async () => {
    const storage = new AsyncLocalStorage<string>();
    const seen: unknown[] = [];
    const timer: NodeJS.Timeout = storage.run('first', () =>
      setTimeout(() => {
        const resource = executionAsyncResource();
        seen.push(storage.getStore(), resource === timer);
      }, 20),
    );
    const first = Number(timer);
    storage.run('pending', () => timer.refresh());
    await sleep(40);
    storage.run('second', () => timer.refresh());
    const second = Number(timer);
    clearTimeout(first);
    clearTimeout(second);
    await sleep(40);
    timer.close();
    timer.refresh();
    await sleep(40);
    trace(`${seen.join(', ')} ${first === second}`);
  });

  it('counts as an active resource only while it is referenced and started', async () => {
    const count = (): number =>
      process.getActiveResourcesInfo().filter((type) => type === 'Timeout').length;
    const before = count();
    const timer = setTimeout(() => {}, 20);
    const counts = [count() - before];
    timer.unref();
    counts.push(count() - before);
    timer.ref();
    counts.push(count() - before);
    await sleep(40);
    counts.push(count() - before);
    trace(`resources ${counts.join(', ')}`);
  });
});

describe('each clock', () => {
  it('shares one time base before and after a wait', async () => {
    const clocks = {
      now: () => performance.now(),
      mark: () => performance.mark('mark').startTime,
      measure: () => performance.measure('from zero').duration,
      'measure from a mark': () => performance.measure('from start', 'start').duration,
      'measure from an option': () => performance.measure('option', { start: 'start' }).duration,
      uptime: () => process.uptime() * 1000,
      instant: () => Temporal.Now.instant().epochMilliseconds,
      zoned: () => Temporal.Now.zonedDateTimeISO().epochMilliseconds,
      plain: () => Date.parse(`${Temporal.Now.plainDateTimeISO('UTC').toString()}Z`),
    };
    performance.mark('start');
    const before = Object.values(clocks).map((read) => read());
    await sleep(400);
    const elapsed = Object.values(clocks).map((read, index) => read() - before[index]!);
    trace(Object.keys(clocks).map((name, index) => `${name} ${Math.floor((elapsed[index]! + 2) / 200)}`).join(', '));
    trace(`gap ${Math.abs(Temporal.Now.instant().epochMilliseconds - Date.now()) < 50}`);
    trace(`given ${performance.mark('given', { startTime: 5 }).startTime}`);
    trace(`given ${performance.measure('given', { start: 5, duration: 7 }).duration}`);
    trace(`detail ${String(performance.measure('detail', { start: 5, detail: 'why' }).detail)}`);
  });
});

describe('a deadline', () => {
  let signal: AbortSignal;
  describe('of a cleanup', () => {
    beforeEach(() => () => block(80), 50);
    it.fails('applies to a cleanup that blocks', (context) => {
      ({ signal } = context);
    });
  });
  describe('of a hook', () => {
    const hang = (): Promise<never> => new Promise(() => {});
    const aborts: string[] = [];
    const traceAbort = ({ signal }: TestContext): void =>
      signal.addEventListener('abort', () => aborts.push(String(signal.reason).split('\n')[0]!));
    describe('before a test', () => {
      beforeEach(traceAbort);
      beforeEach(hang, 50);
      it.fails('aborts the signal', () => {});
    });
    describe('after a test', () => {
      afterEach(hang, 60);
      it.fails('aborts the signal', traceAbort);
    });
    it.fails('aborts the signal of a finished test', (context) => {
      traceAbort(context);
      context.onTestFinished(hang, 70);
    });
    it.fails('aborts the signal of a failed test', (context) => {
      traceAbort(context);
      context.onTestFailed(hang, 80);
      throw new Error('red');
    });
    it.fails('aborts the signal one time', (context) => {
      traceAbort(context);
      onTestFinished(hang, 90);
      onTestFinished(hang, 91);
    });
    afterAll(() => trace(`hooks ${aborts.join(', ')}`));
  });
  describe('of a test', () => {
    it.fails('applies to a test that blocks', () => block(80), 50);
    it.fails('fires before a sleep of the same length', () => sleep(50), 50);
  });
  describe('of a suite', () => {
    beforeAll(() => () => trace('suite cleanup'), 50);
    it('runs a cleanup in time', () => {});
  });
  afterAll(() => trace(`cleanup ${signal.aborted} ${String(signal.reason)}`));
});
