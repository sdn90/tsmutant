import { deepEqual, ok } from 'node:assert/strict';
import { test } from 'node:test';

import type { BaselineReply } from '../protocol.ts';
import { specModule, startFixture, testTimeoutMessage } from './fixture-project.ts';

const reach = (...ids: number[]): string => `__tsmutant.reach?.(${ids.join()});`;

function completed({ outcome }: BaselineReply) {
  ok(outcome.kind === 'completed');
  return outcome;
}

test('the baseline reports reach, value difference and steps for each test', async (context) => {
  const { client } = await startFixture(context, {
    'math.ts': {
      baseline: `${reach(1)} Object.assign(__vite_ssr_exports__, {
        less(a, b) { return ${reach(2, 3).replace(';', '')}, __tsmutant.binary('<', a, b, 2, '<=', 3, true); },
        loop(times) { for (let i = 0; i < times; i++) __tsmutant.steps++; },
      });`,
    },
    'math.spec.ts': specModule(
      `const { less, loop } = await __vite_ssr_import__('./math.ts');
       beforeAll(() => { ${reach(4)} });
       afterAll(() => { ${reach(5)} loop(2); setTimeout(() => {}, 1); });
       describe('suite', () => {
         ${reach(6)}
         it('is less', () => { less(1, 2); loop(3); });
         it('is equal', () => { less(2, 2); setTimeout(() => {}, 1); setInterval(() => {}, 1); });
         it('fails', () => { ${reach(7)} throw new Error('red'); });
         it.skip('skips', () => { ${reach(8)} });
       });`,
      ['./math.ts'],
    ),
  });

  const { tests, outsideTests, concurrentGroups, fileErrors } = completed(await client.baseline(0));
  deepEqual(
    tests.map((result) => ({ ...result, wallMs: 0 })),
    [
      { id: 'suite > is less', outcome: 'passed', wallMs: 0, reached: [2, 3], differing: [], steps: 3, evaluations: 2, timers: 0, isTimeSensitive: false },
      { id: 'suite > is equal', outcome: 'passed', wallMs: 0, reached: [2, 3], differing: [2, 3], steps: 0, evaluations: 2, timers: 2, isTimeSensitive: false },
      { id: 'suite > fails', outcome: 'failed', failedIn: 'body', message: 'Error: red', wallMs: 0, reached: [7], differing: [7], steps: 0, evaluations: 1, timers: 0, isTimeSensitive: false },
      { id: 'suite > skips', outcome: 'skipped', wallMs: 0 },
    ],
  );
  deepEqual(outsideTests, { reached: [1, 4, 5, 6], differing: [1, 4, 5, 6], steps: 2, evaluations: 4, timers: 3, isTimeSensitive: false });
  deepEqual([concurrentGroups, fileErrors], [[], []]);
});

test('a concurrent group runs concurrently and shares its reach', async (context) => {
  const { client, evidence } = await startFixture(context, {
    'group.spec.ts': specModule(`
      const meeting = Array.from({ length: 2 }, () => Promise.withResolvers());
      it('alone', () => { ${reach(1)} });
      it.concurrent('first', async () => { ${reach(2)} meeting[0].resolve(); await meeting[1].promise; });
      it.concurrent('second', async () => { meeting[1].resolve(); await meeting[0].promise; ${reach(3)} });
      describe('nested', () => {
        beforeAll(() => { ${reach(4)} });
        it('sequential', () => {});
      });
      describe.concurrent('nested group', () => {
        beforeAll(() => { ${reach(5)} });
        it('third', () => { ${reach(6)} });
        it('fourth', () => {});
      });`),
  });

  const { tests, concurrentGroups, outsideTests } = completed(await client.baseline(0));
  deepEqual(
    tests.map((result) => [result.id, result.outcome === 'passed' && result.reached]),
    [
      ['alone', [1]],
      ['first', [2, 3]],
      ['second', [2, 3]],
      ['nested > sequential', []],
      ['nested group > third', [5, 6]],
      ['nested group > fourth', [5, 6]],
    ],
  );
  deepEqual(concurrentGroups, [
    ['first', 'second'],
    ['nested group > third', 'nested group > fourth'],
  ]);
  deepEqual(outsideTests.reached, [4, 5, 6]);

  const group = { kind: 'tests', tests: ['first', 'second'] } as const;
  deepEqual((await evidence('group.spec.ts', 1, { selection: group })).outcome, { kind: 'passed' });
  const half = await evidence('group.spec.ts', 1, {
    selection: { kind: 'tests', tests: ['first'] },
  });
  deepEqual(half.outcome, {
    kind: 'failed',
    test: 'first',
    message: testTimeoutMessage(5000),
  });
});

test('a failure of a hook is not a failure of the test body', async (context) => {
  const fails = `throw new Error('red')`;
  const { client } = await startFixture(context, {
    'parts.spec.ts': specModule(`
      describe('body', () => {
        it('throws', () => { ${fails}; });
        it('soft', () => { expect.soft(1).toBe(2); });
        it('misses an assertion', () => { expect.assertions(1); });
        it.fails('does not fail', () => {});
      });
      describe('before', () => { beforeEach(() => { ${fails}; }); it('a', () => {}); });
      describe('soft before', () => { beforeEach(() => { expect.soft(1).toBe(2); }); it('a', () => {}); });
      describe('after', () => { afterEach(() => { ${fails}; }); it('a', () => {}); it('b', () => { ${fails}; }); });
      describe('soft after', () => { afterEach(() => { expect.soft(1).toBe(2); }); it('a', () => {}); });
      describe('cleanup', () => { beforeEach(() => () => { ${fails}; }); it('a', () => {}); });
      it('finished', ({ onTestFinished }) => { onTestFinished(() => { ${fails}; }); });
      it('failed', ({ onTestFailed }) => { onTestFailed(() => { ${fails}; }); ${fails}; });`),
  });
  const { tests, fileErrors } = completed(await client.baseline(0));
  deepEqual(fileErrors, []);
  deepEqual(
    tests.map((result) => [result.id, result.outcome === 'failed' && result.failedIn]),
    [
      ['body > throws', 'body'],
      ['body > soft', 'body'],
      ['body > misses an assertion', 'body'],
      ['body > does not fail', 'body'],
      ['before > a', 'outside-body'],
      ['soft before > a', 'outside-body'],
      ['after > a', 'outside-body'],
      ['after > b', 'outside-body'],
      ['soft after > a', 'outside-body'],
      ['cleanup > a', 'outside-body'],
      ['finished', 'outside-body'],
      ['failed', 'outside-body'],
    ],
  );
});

test('two baseline runs on one worker give the same report', async (context) => {
  const { client } = await startFixture(context, {
    'a.spec.ts': specModule(`${reach(1)} it('a', () => { ${reach(2)} __tsmutant.steps += 4; });`),
  });
  const report = async () => {
    const { tests, outsideTests } = completed(await client.baseline(0));
    return { tests: tests.map((result) => ({ ...result, wallMs: 0 })), outsideTests };
  };
  deepEqual(await report(), await report());
});
