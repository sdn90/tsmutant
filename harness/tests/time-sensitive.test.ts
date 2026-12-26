import { deepEqual, ok } from 'node:assert/strict';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { specModule, startFixture } from './fixture-project.ts';

const node = `const node = (name) => process.getBuiltinModule('node:' + name);
  const sleep = (delay) => new Promise((done) => setTimeout(done, delay));`;

async function measure(context: TestContext, body: string) {
  const { client } = await startFixture(context, { 'time.spec.ts': specModule(`${node}\n${body}`) });
  const { outcome } = await client.baseline(0);
  ok(outcome.kind === 'completed');
  deepEqual(outcome.fileErrors, []);
  const tests = outcome.tests.map((result) => {
    ok(result.outcome === 'passed', JSON.stringify(result));
    return [result.id, result.isTimeSensitive] as const;
  });
  return { tests: Object.fromEntries(tests), outsideTests: outcome.outsideTests.isTimeSensitive };
}

const testsOf = (bodies: Readonly<Record<string, string>>): string =>
  Object.entries(bodies)
    .map(([name, body]) => `it('${name}', async () => { ${body}; });`)
    .join('\n');

const eachIs = (bodies: Readonly<Record<string, string>>, isTimeSensitive: boolean): object =>
  Object.fromEntries(Object.keys(bodies).map((name) => [name, isTimeSensitive]));

test('each way to read a clock makes a test time-sensitive', async (context) => {
  const reads = {
    'Date.now': 'Date.now()',
    'new Date': 'new Date()',
    'Date as a function': 'Date()',
    'performance.now': 'performance.now()',
    'performance.mark': `performance.mark('a')`,
    'performance.measure': `performance.measure('a')`,
    'process.hrtime': 'process.hrtime()',
    'process.hrtime.bigint': 'process.hrtime.bigint()',
    'process.uptime': 'process.uptime()',
    'Temporal.Now': `typeof Temporal === 'undefined' ? Date.now() : Temporal.Now.instant()`,
    'the real time of vitest': 'vi.getRealSystemTime()',
    'the real clock beside fake timers': `vi.useFakeTimers({ toFake: ['setTimeout'] }); Date.now(); vi.useRealTimers()`,
    'the real clock after fake timers': 'vi.useFakeTimers(); vi.useRealTimers(); performance.now()',
  };
  const { tests, outsideTests } = await measure(context, testsOf(reads));
  deepEqual(tests, eachIs(reads, true));
  deepEqual(outsideTests, false);
});

test('work that processor time cannot change does not make a test time-sensitive', async (context) => {
  const works = {
    nothing: '',
    'a given date': 'new Date(5).getTime()',
    'a virtual timer': 'await sleep(300)',
    'vi.waitFor': `let count = 0; await vi.waitFor(() => { if (++count < 3) throw new Error('early'); })`,
    'fake time': `vi.useFakeTimers();
      const start = Date.now();
      const elapsed = sleep(100).then(() => [Date.now() - start, new Date() - start, performance.now() > 0]);
      vi.advanceTimersByTime(100);
      expect(await elapsed).toEqual([100, 100, true]);
      vi.useRealTimers()`,
    'a timer that never fires': 'setTimeout(() => {}, 1e6)',
  };
  const { tests, outsideTests } = await measure(
    context,
    `beforeEach(() => () => {}); afterEach(() => {}); ${testsOf(works)}`,
  );
  deepEqual(tests, eachIs(works, false));
  deepEqual(outsideTests, false);
});

test('a timer that waits in real time beside pending work makes a test time-sensitive', async (context) => {
  const { tests } = await measure(
    context,
    `it('waits alone', () => sleep(4000));
    it('waits beside a file read', async () => {
      let isRead = false;
      const read = node('fs/promises').readFile(process.execPath).then(() => { isRead = true; });
      await Promise.race([sleep(4000), read]);
      expect(isRead).toBe(true);
    });`,
  );
  deepEqual(tests, { 'waits alone': false, 'waits beside a file read': true });
});

test('a hook of a test belongs to the test, and other work belongs to the file', async (context) => {
  const hooks = `describe('hooks', () => {
      beforeEach(() => { Date.now(); });
      it('a', () => {});
    });
    it('b', () => {});`;
  deepEqual(await measure(context, hooks), { tests: { 'hooks > a': true, b: false }, outsideTests: false });
  for (const outside of ['Date.now();', 'beforeAll(() => { Date.now(); });', 'afterAll(() => { Date.now(); });']) {
    const measured = await measure(context, `${outside} it('a', () => {});`);
    deepEqual(measured, { tests: { a: false }, outsideTests: true }, outside);
  }
});

test('the tests of a concurrent group share their time sensitivity', async (context) => {
  const { tests } = await measure(
    context,
    `it.concurrent('reads', async () => { Date.now(); });
     it.concurrent('does not read', async () => {});
     it('is alone', () => {});`,
  );
  deepEqual(tests, { reads: true, 'does not read': true, 'is alone': false });
});
