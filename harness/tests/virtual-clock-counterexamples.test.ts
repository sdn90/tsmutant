import { deepEqual, match, ok } from 'node:assert/strict';
import { test } from 'node:test';

import { specModule, startFixture } from './fixture-project.ts';

const passed = { kind: 'passed' } as const;
const sleep = `const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));`;
const block = `const block = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);`;

function stockPasses(name: string, source: string): void {
  test(name, async (context) => {
    const { evidence } = await startFixture(context, { 'clock.spec.ts': specModule(source) });
    deepEqual((await evidence('clock.spec.ts', null)).outcome, passed);
  });
}

stockPasses('vi.waitFor counts callback time toward the polling interval', `
  ${block}
  it('gets a third attempt before the timeout', async () => {
    let attempts = 0;
    await vi.waitFor(() => {
      if (++attempts === 2) block(200);
      expect(attempts).toBe(3);
    }, { interval: 250, timeout: 600 });
  });`);

stockPasses('overdue timers finish before an immediate they schedule', `
  ${sleep}
  ${block}
  it('drains the timers phase', async () => {
    const order = [];
    setTimeout(() => {
      order.push('first');
      setImmediate(() => order.push('immediate'));
    }, 20);
    setTimeout(() => order.push('second'), 30);
    setTimeout(() => order.push('third'), 40);
    block(100);
    await sleep(150);
    expect(order.join(' ')).toBe('first second third immediate');
  });`);

stockPasses('a performance mark shares the time base of an earlier performance.now', `
  ${sleep}
  it('measures the wait up to the first mark', async () => {
    const start = performance.now();
    await sleep(300);
    expect(performance.mark('end').startTime - start).toBeGreaterThan(200);
  });`);

test('a beforeEach cleanup inherits the hook timeout', async (context) => {
  const { evidence } = await startFixture(context, {
    'cleanup.spec.ts': specModule(`
      ${sleep}
      beforeEach(() => () => sleep(300), 50);
      it('finishes before cleanup', () => {});`),
  });
  const { outcome } = await evidence('cleanup.spec.ts', null);
  ok(outcome.kind === 'failed', JSON.stringify(outcome));
  match(outcome.message, /Hook timed out in 50ms\./);
});

stockPasses('the test deadline includes work before the first await', `
  ${block}
  ${sleep}
  let aborted = false;
  it.fails('exceeds the combined deadline', async ({ signal }) => {
    signal.addEventListener('abort', () => { aborted = true; });
    block(200);
    await sleep(200);
  }, 300);
  it('aborted the timed out test', () => expect(aborted).toBe(true));`);

stockPasses('a test timeout gives the signal the full Vitest error', `
  ${sleep}
  let reason;
  it.fails('times out', async ({ signal }) => {
    signal.addEventListener('abort', () => { reason = signal.reason; });
    await sleep(300);
  }, 50);
  it('names the timeout setting', () => expect(reason.message).toContain('testTimeout'));`);

stockPasses('aborting a paused interval stops new ticks', `
  ${sleep}
  it('rejects the next pull after cancellation', async () => {
    const { setInterval } = process.getBuiltinModule('node:timers/promises');
    const controller = new AbortController();
    const ticks = setInterval(30, 'tick', { signal: controller.signal });
    await ticks.next();
    controller.abort();
    await sleep(150);
    await expect(ticks.next()).rejects.toMatchObject({ name: 'AbortError' });
  });`);

stockPasses('stopping abort event propagation cannot prevent timer cancellation', `
  it('rejects an aborted sleep', async () => {
    const { setTimeout } = process.getBuiltinModule('node:timers/promises');
    const controller = new AbortController();
    controller.signal.addEventListener('abort', (event) => event.stopImmediatePropagation());
    const pending = setTimeout(100, 'done', { signal: controller.signal });
    controller.abort();
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
  });`);

stockPasses('an aborted sleep settles after a competing promise with cleanup', `
  it('finishes the fallback first', async () => {
    const { setTimeout } = process.getBuiltinModule('node:timers/promises');
    const controller = new AbortController();
    const pending = setTimeout(200, 'done', { signal: controller.signal }).catch(() => 'aborted');
    controller.abort();
    const fallback = Promise.resolve('fallback').finally(() => {});
    expect(await Promise.race([pending, fallback])).toBe('fallback');
  });`);

stockPasses('a timeout callback runs in its own timer resource', `
  it('identifies the executing timeout', async () => {
    const { executionAsyncResource } = process.getBuiltinModule('node:async_hooks');
    const matches = await new Promise((resolve) => {
      const timer = setTimeout(() => resolve(executionAsyncResource() === timer), 30);
    });
    expect(matches).toBe(true);
  });`);

stockPasses('refresh after firing takes the current async context', `
  ${sleep}
  it('uses the context that reactivated the timeout', async () => {
    const { AsyncLocalStorage } = process.getBuiltinModule('node:async_hooks');
    const storage = new AsyncLocalStorage();
    const seen = [];
    const timer = storage.run('first', () => setTimeout(() => seen.push(storage.getStore()), 30));
    await sleep(100);
    storage.run('second', () => timer.refresh());
    await sleep(100);
    expect(seen).toEqual(['first', 'second']);
  });`);

stockPasses('clearing an expired numeric ID leaves the handle reusable', `
  ${sleep}
  it('fires again after refresh', async () => {
    const callback = vi.fn();
    const timer = setTimeout(callback, 30);
    const id = +timer;
    await sleep(100);
    clearTimeout(id);
    timer.refresh();
    await sleep(100);
    expect(callback).toHaveBeenCalledTimes(2);
  });`);

stockPasses('a referenced timeout appears in active resources', `
  it('can detect a timer leak', () => {
    const count = () => process.getActiveResourcesInfo().filter((type) => type === 'Timeout').length;
    const before = count();
    const timer = setTimeout(() => {}, 1000);
    try {
      expect(count()).toBe(before + 1);
    } finally {
      clearTimeout(timer);
    }
  });`);

stockPasses('a delay above the signed 32-bit limit emits an overflow warning', `
  ${sleep}
  it('warns when clamping the delay', async () => {
    const warning = new Promise((resolve) => process.once('warning', (event) => resolve(event.name)));
    setTimeout(() => {}, 2 ** 31);
    expect(await Promise.race([warning, sleep(150)])).toBe('TimeoutOverflowWarning');
  });`);

stockPasses('scheduler.wait requires its scheduler receiver', `
  it('rejects a detached call', () => {
    const { wait } = process.getBuiltinModule('node:timers/promises').scheduler;
    expect(() => wait(1)).toThrow(TypeError);
  });`);

test('a completed WebAssembly compile does not disable skips in the next run', async (context) => {
  const { evidence } = await startFixture(context, {
    'sleep.spec.ts': specModule(`${sleep} it('sleeps', () => sleep(1200));`),
    'compile.spec.ts': specModule(`
      it('compiles an empty module', async () => {
        await WebAssembly.compile(Uint8Array.of(0, 97, 115, 109, 1, 0, 0, 0));
      });`),
  });
  const runSleep = () => evidence('sleep.spec.ts', null, { wallClockLimitMs: 600 });
  deepEqual((await runSleep()).outcome, passed);
  const compile = await evidence('compile.spec.ts', null);
  deepEqual([compile.outcome, compile.process], [passed, { kind: 'clean' }]);
  deepEqual((await runSleep()).outcome, passed);
});
