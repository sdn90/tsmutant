import { deepEqual, equal, match, ok } from 'node:assert/strict';
import { test } from 'node:test';

import { specModule, startFixture, testTimeoutMessage } from './fixture-project.ts';

const passed = { kind: 'passed' } as const;

const endlessLoop =
  'for (;;) { if (++__tsmutant.steps > __tsmutant.budget) __tsmutant.overBudget(); }';

test('a mutant changes a value that a module computes at load', async (context) => {
  const { evidence } = await startFixture(context, {
    'limit.ts': {
      baseline: 'Object.assign(__vite_ssr_exports__, { limit: 1 });',
      mutant: 'Object.assign(__vite_ssr_exports__, { limit: __tsmutant.active === 1 ? 2 : 1 });',
    },
    'limit.spec.ts': specModule(
      `const { limit } = await __vite_ssr_import__('./limit.ts');
       describe('limit', () => { it('is one', () => { expect(limit).toBe(1); }); });`,
      ['./limit.ts'],
    ),
  });

  const { outcome } = await evidence('limit.spec.ts', 1);
  ok(outcome.kind === 'failed');
  equal(outcome.test, 'limit > is one');
  match(outcome.message, /expected 2 to be 1/);
  deepEqual((await evidence('limit.spec.ts', 2)).outcome, passed);
  deepEqual((await evidence('limit.spec.ts', null)).outcome, passed);
});

test('a selection runs only the selected tests, in file order', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'order.spec.ts': specModule(`
      for (const name of ['a', 'b', 'c']) it(name, () => trace(name));
      describe('unselected', () => {
        beforeAll(() => trace('unselected beforeAll'));
        it('d', () => trace('d'));
      });
      it('a', () => trace('second a'));`),
  });

  const { outcome } = await evidence('order.spec.ts', 1, {
    selection: { kind: 'tests', tests: ['a #2', 'c', 'a'] },
  });
  deepEqual(outcome, passed);
  deepEqual(trace(), ['a', 'c', 'second a']);
});

test('a selected test that the mutant removes is reported as missing', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'names.spec.ts': specModule(`
      it('kept', () => trace('kept'));
      if (__tsmutant.active !== 1) it('removed', () => {});`),
  });

  const selection = { kind: 'tests', tests: ['kept', 'removed'] } as const;
  deepEqual((await evidence('names.spec.ts', 1, { selection })).outcome, {
    kind: 'missing-tests',
    tests: ['removed'],
  });
  deepEqual(trace(), []);
});

test('a run stops at the first failure and still runs the hooks that clean up', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'stop.spec.ts': specModule(`
      afterAll(() => trace('afterAll'));
      afterEach(() => trace('afterEach'));
      it('passes', () => trace('passes'));
      it('fails', () => { throw new Error('killed'); });
      it('never runs', () => trace('never runs'));
      describe('never opens', () => {
        beforeAll(() => trace('never opens'));
        it('never runs', () => {});
      });`),
  });

  deepEqual((await evidence('stop.spec.ts', 1)).outcome, {
    kind: 'failed',
    test: 'fails',
    message: 'Error: killed',
  });
  deepEqual(trace(), ['passes', 'afterEach', 'afterEach', 'afterAll']);
});

test('a known failing test runs, and its result does not decide the run', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'known.spec.ts': specModule(`
      let isPrepared = false;
      it('red', () => {
        trace('red');
        isPrepared = true;
        if (__tsmutant.active !== 1) throw new Error('known');
      });
      it('needs red', () => {
        trace('needs red');
        expect(isPrepared).toBe(true);
        if (__tsmutant.active === 2) throw new Error('killed');
      });`),
  });
  const knownFailing = ['red'];
  for (const mutant of [null, 1]) {
    deepEqual((await evidence('known.spec.ts', mutant, { knownFailing })).outcome, passed);
  }
  deepEqual(trace(), ['red', 'needs red', 'red', 'needs red']);
  deepEqual((await evidence('known.spec.ts', 2, { knownFailing })).outcome, {
    kind: 'failed',
    test: 'needs red',
    message: 'Error: killed',
  });
});

test('a known failing test does not hide a file error or an endless loop', async (context) => {
  const { evidence } = await startFixture(context, {
    'hook.spec.ts': specModule(`
      afterAll(() => { if (__tsmutant.active === 1) throw new Error('no end'); });
      it('red', () => { if (__tsmutant.active === 2) { ${endlessLoop} } throw new Error('known'); });`),
  });
  const knownFailing = ['red'];
  deepEqual((await evidence('hook.spec.ts', 1, { knownFailing })).outcome, {
    kind: 'failed',
    test: null,
    message: 'Error: no end',
  });
  const endless = await evidence('hook.spec.ts', 2, { knownFailing });
  deepEqual(endless.outcome, { kind: 'over-budget', limit: 'steps' });
});

test('a known failing test that a mutant renames is missing, not a failure', async (context) => {
  const { evidence } = await startFixture(context, {
    'named.spec.ts': specModule(`
      it(__tsmutant.active === 1 ? 'other' : 'red', () => { throw new Error('known'); });`),
  });
  deepEqual((await evidence('named.spec.ts', 1, { knownFailing: ['red'] })).outcome, {
    kind: 'missing-tests',
    tests: ['red'],
  });
});

test('a failure outside a test body fails the run', async (context) => {
  const { evidence } = await startFixture(context, {
    'load.spec.ts': specModule(`throw new Error('no load');`),
    'hook.spec.ts': specModule(`afterAll(() => { throw new Error('no end'); }); it('a', () => {});`),
    'empty.spec.ts': specModule(''),
    'unhandled.spec.ts': specModule(`it('a', () => { Promise.reject(new Error('nobody waits')); });`),
  });

  for (const [spec, expected] of [
    ['load.spec.ts', /no load/],
    ['hook.spec.ts', /no end/],
    ['empty.spec.ts', /No test found/],
    ['unhandled.spec.ts', /nobody waits/],
  ] as const) {
    const { outcome } = await evidence(spec, 1);
    ok(outcome.kind === 'failed', spec);
    equal(outcome.test, null);
    match(outcome.message, expected);
  }
});

test('an endless loop ends as over budget, also when user code catches the error', async (context) => {
  const { evidence } = await startFixture(context, {
    'loop.spec.ts': specModule(`it('loops', () => { ${endlessLoop} });`),
    'caught.spec.ts': specModule(`it('loops', () => { try { ${endlessLoop} } catch {} });`),
    'load.spec.ts': specModule(`try { ${endlessLoop} } catch {} it('a', () => {});`),
    'exact.spec.ts': specModule(`it('loops 1000 times', () => {
      for (let count = 0; count < 1000; count++) {
        if (++__tsmutant.steps > __tsmutant.budget) __tsmutant.overBudget();
      }
    });`),
  });

  const overSteps = { kind: 'over-budget', limit: 'steps' } as const;
  for (const spec of ['loop.spec.ts', 'caught.spec.ts', 'load.spec.ts']) {
    const reply = await evidence(spec, 1);
    deepEqual(reply.outcome, overSteps, spec);
    deepEqual(reply.process, { kind: 'clean' }, spec);
  }
  const exact = await evidence('exact.spec.ts', 1);
  deepEqual([exact.outcome, exact.steps], [passed, 1000]);
  const tooSmall = { stepBudget: { outsideTests: 999, tests: {} } };
  deepEqual((await evidence('exact.spec.ts', 1, tooSmall)).outcome, overSteps);
});

test('an endless iterator in native code ends as over budget and leaves a clean process', async (context) => {
  const { evidence } = await startFixture(context, {
    'iterator.spec.ts': specModule(`it('collects', () => {
      let left = 3;
      const next = () => {
        if (++__tsmutant.steps > __tsmutant.budget) __tsmutant.overBudget();
        return { value: 0, done: __tsmutant.active === 1 ? false : left-- === 0 };
      };
      expect(Array.from({ [Symbol.iterator]: () => ({ next }) })).toHaveLength(3);
    });`),
  });

  const endless = await evidence('iterator.spec.ts', 1);
  deepEqual(endless.outcome, { kind: 'over-budget', limit: 'steps' });
  deepEqual(endless.process, { kind: 'clean' });
  const other = await evidence('iterator.spec.ts', 2);
  deepEqual([other.outcome, other.steps], [passed, 4]);
});

test('a wait that cannot end meets its timeout at once and leaves a clean process', async (context) => {
  const { evidence } = await startFixture(context, {
    'test.spec.ts': specModule(`it('waits', () => new Promise(() => {}));`),
    'group.spec.ts': specModule(`
      it.concurrent('long', () => new Promise(() => {}), 9000);
      it.concurrent('short', () => new Promise(() => {}), 3000);`),
    'fails.spec.ts': specModule(`it.fails('waits', () => new Promise(() => {}));`),
    'load.spec.ts': specModule(`await new Promise(() => {});`),
    'endless.spec.ts': specModule(`it('waits', () => new Promise(() => {}), 0);`),
  });
  const timeout = (name: string, limit: number) =>
    ({ kind: 'failed', test: name, message: testTimeoutMessage(limit) }) as const;
  const noProgress = { kind: 'over-budget', limit: 'no-progress' } as const;

  for (const [spec, expected] of [
    ['test.spec.ts', timeout('waits', 5000)],
    ['group.spec.ts', timeout('short', 3000)],
    ['fails.spec.ts', passed],
    ['load.spec.ts', noProgress],
    ['endless.spec.ts', noProgress],
  ] as const) {
    const reply = await evidence(spec, 1, { wallClockLimitMs: 60_000 });
    deepEqual(reply.outcome, expected, spec);
    deepEqual(reply.process, { kind: 'clean' }, spec);
    ok(reply.wallMs < 1000, `${spec} took ${reply.wallMs} ms`);
  }
});

test('a wait for a timer, a thread or a file does not end early', async (context) => {
  const waits = {
    timeout: 'new Promise((done) => setTimeout(done, 50))',
    'timeout without reference': 'new Promise((done) => setTimeout(done, 50).unref())',
    'abort signal': `new Promise((done) => {
      const signal = AbortSignal.timeout(50);
      signal.onabort = done;
    })`,
    'promise timer without reference': `node('timers/promises').setTimeout(50, 0, { ref: false })`,
    'shared memory': 'Atomics.waitAsync(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 50).value',
    scrypt: `new Promise((done) => node('crypto').scrypt('a', 'b', 64, { N: 16384 }, done))`,
    digest: `crypto.subtle.digest('SHA-256', new Uint8Array(5e7))`,
    compression: `new Promise((done) => node('zlib').gzip(node('crypto').randomBytes(5e6), done))`,
    file: `node('fs/promises').readFile(process.execPath)`,
    process: `new Promise((done) => node('child_process').spawn('sleep', ['0.05']).on('exit', done).unref())`,
    'immediate before processor work': `new Promise((done) => setImmediate(done)).then(() => {
      const end = performance.now() + 30;
      while (performance.now() < end);
    })`,
  };
  const specs = Object.fromEntries(
    Object.entries(waits).map(([name, wait]) => [
      `${name}.spec.ts`,
      specModule(`const node = (name) => process.getBuiltinModule('node:' + name);
        it('waits', async () => { await ${wait}; trace('${name}'); });`),
    ]),
  );
  for (const spec of Object.keys(specs)) {
    const { evidence, trace } = await startFixture(context, { [spec]: specs[spec]! });
    deepEqual((await evidence(spec, 1)).outcome, passed, spec);
    deepEqual(trace(), [spec.replace('.spec.ts', '')]);
  }
});

test('a sleep that repeats without an end meets the deadline of its test', async (context) => {
  const { evidence } = await startFixture(context, {
    'global.spec.ts': specModule(`it('sleeps', async () => {
      for (;;) await new Promise((done) => setTimeout(done, 50));
    });`),
    'module.spec.ts': specModule(`it('sleeps', async () => {
      for (;;) await process.getBuiltinModule('node:timers/promises').setTimeout(50);
    });`),
  });

  for (const spec of ['global.spec.ts', 'module.spec.ts']) {
    const reply = await evidence(spec, 1);
    const message = testTimeoutMessage(5000);
    deepEqual(reply.outcome, { kind: 'failed', test: 'sleeps', message });
    deepEqual(reply.process, { kind: 'clean' });
    ok(reply.wallMs < 1000);
  }
});

test('work that repeats without an end is over the wall-clock limit', async (context) => {
  const { evidence } = await startFixture(context, {
    'turns.spec.ts': specModule(`it('turns', async () => {
      for (;;) await new Promise((done) => setImmediate(done));
    });`),
  });
  const reply = await evidence('turns.spec.ts', 1, { wallClockLimitMs: 100 });
  deepEqual(reply.outcome, { kind: 'over-budget', limit: 'wall-clock' });
  ok(reply.wallMs > 90 && reply.wallMs < 1000);
});

test('a test gets its own share of the step budget only when it starts', async (context) => {
  const { evidence } = await startFixture(context, {
    'steps.spec.ts': specModule(`
      const useSteps = (count) => {
        for (let step = 0; step < count; step++) {
          if (++__tsmutant.steps > __tsmutant.budget) __tsmutant.overBudget();
        }
      };
      it('small', () => useSteps(__tsmutant.active === 2 ? 11 : 10));
      it('large', () => useSteps(500));`),
  });
  const stepBudget = { outsideTests: 0, tests: { small: 10, large: 500 } };
  const within = await evidence('steps.spec.ts', 1, { stepBudget });
  deepEqual([within.outcome, within.steps], [passed, 510]);
  const over = await evidence('steps.spec.ts', 2, { stepBudget });
  deepEqual([over.outcome, over.steps], [{ kind: 'over-budget', limit: 'steps' }, 11]);
});

test('a test that starts more timers than its share is over budget', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'sleep.spec.ts': specModule(`
      const sleep = () => new Promise((done) => setTimeout(done, 1));
      it('sleeps 2 times', async () => { await sleep(); await sleep(); trace('first'); });
      it('sleeps until it ends', async () => {
        for (let turn = 0; __tsmutant.active === 1 || turn < 3; turn += 1) await sleep();
      });`),
  });
  const budget = (first: number, second: number) => ({
    timerBudget: {
      outsideTests: 0,
      tests: { 'sleeps 2 times': first, 'sleeps until it ends': second },
    },
  });
  const overTimers = { kind: 'over-budget', limit: 'timers' } as const;

  deepEqual((await evidence('sleep.spec.ts', 2, budget(2, 3))).outcome, passed);
  deepEqual((await evidence('sleep.spec.ts', 2, budget(1, 100))).outcome, overTimers);
  deepEqual(trace(), ['first']);
  const endless = await evidence('sleep.spec.ts', 1, budget(2, 10));
  deepEqual([endless.outcome, endless.timers], [overTimers, 13]);
  deepEqual(endless.process, { kind: 'clean' });
});

test('an evidence run does not see module state from the run before', async (context) => {
  const { evidence } = await startFixture(context, {
    'counter.ts': {
      baseline: `let count = 0; Object.assign(__vite_ssr_exports__, { next: () => ++count });`,
    },
    'counter.spec.ts': specModule(
      `const { next } = await __vite_ssr_import__('./counter.ts');
       it('starts at one', () => { expect(next()).toBe(1); });`,
      ['./counter.ts'],
    ),
  });

  for (let run = 0; run < 3; run += 1) {
    deepEqual((await evidence('counter.spec.ts', 1)).outcome, passed);
  }
});

test('modules that import each other load once, with live bindings', async (context) => {
  const exportName = (name: string, value: string) =>
    `Object.defineProperty(__vite_ssr_exports__, '${name}', { enumerable: true, configurable: true, get: () => ${value} });`;
  const { evidence, trace } = await startFixture(context, {
    'even.ts': {
      imports: ['./odd.ts'],
      baseline: `${exportName('isEven', 'isEven')}
        const odd = await __vite_ssr_import__('./odd.ts'); trace('even');
        const isEven = (n) => n === 0 || odd.isOdd(n - 1);`,
    },
    'odd.ts': {
      imports: ['./even.ts'],
      baseline: `${exportName('isOdd', 'isOdd')}
        const even = await __vite_ssr_import__('./even.ts'); trace('odd');
        const isOdd = (n) => n !== 0 && even.isEven(n - 1);`,
    },
    'cycle.spec.ts': specModule(
      `const [even, odd] = await Promise.all([__vite_ssr_dynamic_import__('./even.ts'), __vite_ssr_dynamic_import__('./odd.ts')]);
       it('is odd', () => { expect([even.isEven(7), odd.isOdd(7)]).toEqual([false, true]); });`,
      ['./even.ts', './odd.ts'],
    ),
  });

  deepEqual((await evidence('cycle.spec.ts', 1, { wallClockLimitMs: 500 })).outcome, passed);
  deepEqual(trace().toSorted(), ['even', 'odd']);
});
