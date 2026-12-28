import { deepEqual, equal, match, ok } from 'node:assert/strict';
import { existsSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { after, before, describe, test } from 'node:test';

import { directoryState } from '../dev/directory-state.ts';
import type { BaselineTest, EvidenceOutcome, Reach } from '../protocol.ts';
import { skipWithoutBinary, StockProject } from './stock-lane-project.ts';
import type { Files, LaneClient } from './stock-lane-project.ts';

const config = `
  import { defineConfig } from 'vitest/config';
  export default defineConfig({
    resolve: { alias: { '@': new URL('./src', import.meta.url).pathname } },
    define: { __RATE__: '3' },
    test: { setupFiles: ['./tests/setup.ts'], testTimeout: 1500 },
  });
`;

const features: Files = {
  'vitest.config.ts': config,
  'src/currency.ts': `export const currency = () => 'euro';`,
  'src/price.ts': `
    declare const __RATE__: number;
    export const price = (count: number) => count * __RATE__;`,
  'src/label.ts': `
    import { price } from '@/price';
    export const label = (count: number) => 'costs ' + price(count);`,
  'src/badge.ts': `
    export const badge = (document: Document, name: string) => {
      const element = document.createElement(name);
      element.textContent = 'new';
      return element.outerHTML;
    };`,
  'tests/setup.ts': `
    import { currency } from '@/currency';
    Object.assign(globalThis, { currency: currency() });`,
  'tests/setup.test.ts': `
    import { expect, it } from 'vitest';
    it('has a currency', () => { expect(Reflect.get(globalThis, 'currency')).toBe('euro'); });`,
  'tests/defined.test.ts': `
    import { expect, it } from 'vitest';
    import { price } from '@/price';
    it('uses the rate', () => { expect(price(2)).toBe(6); });`,
  'tests/mocked.test.ts': `
    import { expect, it, vi } from 'vitest';
    import { label } from '@/label';
    const { fake } = vi.hoisted(() => ({ fake: vi.fn(() => 7) }));
    vi.mock('@/price', () => ({ price: fake }));
    it('uses the mock', () => {
      expect(label(2)).toBe('costs 7');
      expect(fake).toHaveBeenCalledWith(2);
    });`,
  'tests/badge.test.ts': `
    // @vitest-environment jsdom
    import { expect, it } from 'vitest';
    import { badge } from '@/badge';
    it('makes an element', () => { expect(badge(document, 'b')).toBe('<b>new</b>'); });`,
  'tests/badge.happy-dom.test.ts': `
    // @vitest-environment happy-dom
    import { expect, it } from 'vitest';
    import { badge } from '@/badge';
    it('makes an element', () => { expect(badge(document, 'b')).toBe('<b>new</b>'); });`,
  'tests/.hidden/price.test.ts': `
    import { expect, it } from 'vitest';
    import { price } from '@/price';
    it('has no price for nothing', () => { expect(price(0)).toBe(0); });`,
};

const lifeCycle: Files = {
  'src/age.ts': `export const isAdult = (age: number) => age >= 18;`,
  'src/count.ts': `
    export function countTo(end: number) {
      let count = 0;
      while (count < end) { count++; }
      return count;
    }`,
  'src/names.ts': `export const names = (first: string) => [first, 'bob'];`,
  'src/pause.ts': `
    export function pause(milliseconds: number) {
      const cell = new Int32Array(new SharedArrayBuffer(4));
      return Atomics.wait(cell, 0, 0, milliseconds > 5 ? Infinity : 0);
    }`,
  'src/reply.ts': `
    export const reply = (isReady: boolean) =>
      new Promise<string>((resolve) => { if (isReady) resolve('ready'); });`,
  'src/rejection.ts': `
    export function check(count: number) {
      if (count < 1) void Promise.reject(new Error('left alone'));
    }`,
  'tests/hook.test.ts': `
    import { beforeAll, describe, expect, it } from 'vitest';
    import { isAdult } from '../src/age';
    describe('an adult', () => {
      beforeAll(() => { if (!isAdult(18)) throw new Error('not an adult'); });
      it('has a hook', () => { expect(1).toBe(1); });
    });`,
  'tests/count.test.ts': `
    import { expect, it } from 'vitest';
    import { countTo } from '../src/count';
    it('counts', () => { expect(countTo(3)).toBe(3); });`,
  'tests/catches.test.ts': `
    import { it } from 'vitest';
    import { countTo } from '../src/count';
    it('catches each error', () => { try { countTo(3); } catch {} });`,
  'tests/always-catches.test.ts': `
    import { it } from 'vitest';
    import { countTo } from '../src/count';
    const untilItReturns = new Function('work', 'for (;;) { try { work(); return; } catch {} }');
    it('tries again', () => { untilItReturns(() => countTo(3)); });`,
  'tests/names.test.ts': `
    import { expect, it } from 'vitest';
    import { names } from '../src/names';
    it.each(names('ada'))('knows %s', (name) => { expect(name).toBeDefined(); });`,
  'tests/pause.test.ts': `
    import { expect, it } from 'vitest';
    import { pause } from '../src/pause';
    it('ends', () => { expect(pause(1)).toBe('timed-out'); });`,
  'tests/reply.test.ts': `
    import { expect, it } from 'vitest';
    import { reply } from '../src/reply';
    it('is ready', async () => { expect(await reply(true)).toBe('ready'); }, 300);`,
  'tests/rejection.test.ts': `
    import { it } from 'vitest';
    import { check } from '../src/rejection';
    it('checks', () => { check(3); });`,
  'tests/order.test.ts': `
    import { appendFileSync } from 'node:fs';
    import { expect, it } from 'vitest';
    import { isAdult } from '../src/age';
    const note = (name: string) => appendFileSync('../order.txt', name + ' ');
    it('is red', () => { note('red'); expect(1).toBe(2); });
    it('is an adult', () => { note('adult'); expect(isAdult(18)).toBe(true); });
    it('comes later', () => { note('later'); });`,
};

const attribution: Files = {
  'vitest.config.ts': `export default { test: { testTimeout: 1500 } };`,
  'src/steps.ts': `
    export const atLoad = () => 'load';
    export const inHook = () => 'hook';
    export const inFirst = () => 'first';
    export const inSecond = () => 'second';
    export const afterAwait = () => 'after';`,
  'tests/reach.test.ts': `
    import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
    import { afterAwait, atLoad, inFirst, inHook, inSecond } from '../src/steps';
    atLoad();
    describe('group', () => {
      beforeAll(() => { inHook(); });
      it('is first', async () => { inFirst(); await null; afterAwait(); });
    });
    it('is second', () => { inSecond(); });
    it.skip('is skipped', () => {});`,
  'tests/concurrent.test.ts': `
    import { describe, it } from 'vitest';
    import { afterAwait, inFirst, inSecond } from '../src/steps';
    it.concurrent('is first', async () => { inFirst(); await null; afterAwait(); });
    it.concurrent('is second', async () => { inSecond(); });
    it('is alone', () => {});`,
  'src/late.ts': `export const late = 1 + 1; export const inLate = () => 'late';`,
  'tests/late-module.test.ts': `
    import { expect, it } from 'vitest';
    it('loads the module', async () => { (await import('../src/late')).inLate(); });
    it('uses its value', async () => { expect((await import('../src/late')).late).toBe(2); });`,
  'tests/clock.test.ts': `
    import { expect, it, vi } from 'vitest';
    const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
    it('is steady', () => { expect(new Date(0).getTime()).toBe(0); });
    it('waits', async () => { await pause(1); });
    it('reads now', () => { Date.now(); });
    it('makes a date', () => { new Date(); });
    it('polls', async () => { await expect.poll(() => 1).toBe(1); });
    it('waits for', async () => { await vi.waitFor(() => {}); });
    it('has a fake clock', async () => {
      vi.useFakeTimers();
      const waited = pause(1000);
      Date.now();
      await vi.advanceTimersByTimeAsync(1000);
      await waited;
      vi.useRealTimers();
    });`,
  'tests/processes.test.ts': `
    import { execFile, spawn } from 'node:child_process';
    import { once } from 'node:events';
    import { promisify } from 'node:util';
    import { expect, it } from 'vitest';
    it('is steady', () => {});
    it('spawns', async () => {
      expect(await once(spawn(process.execPath, ['--version']), 'close')).toEqual([0, null]);
    });
    it('awaits a file', async () => {
      const { stdout } = await promisify(execFile)(process.execPath, ['--version']);
      expect(stdout).toContain(process.version);
    });`,
  'tests/sockets.test.ts': `
    import { once } from 'node:events';
    import { createServer as createHttpServer } from 'node:http';
    import { createServer } from 'node:net';
    import { it } from 'vitest';
    it('is steady', () => {});
    for (const [name, create] of [['listens', createServer], ['serves', createHttpServer]]) {
      it(name, async () => {
        const server = create();
        await once(server.listen(0, '127.0.0.1'), 'listening');
        server.close();
        await once(server, 'close');
      });
    }`,
  'tests/planned.test.ts': `
    import { it } from 'vitest';
    import '../src/late';
    it.todo('is planned');
    it.skip('is skipped', () => {});`,
  'tests/failures.test.ts': `
    import { afterEach, beforeEach, describe, expect, it } from 'vitest';
    it('fails in its body', () => { expect(1).toBe(2); });
    describe('after', () => {
      afterEach(() => { throw new Error('no cleanup'); });
      it('fails after its body', () => {});
      it('fails in both', () => { expect(1).toBe(2); });
    });
    describe('before', () => {
      beforeEach(() => { throw new Error('no start'); });
      it('fails before its body', () => {});
    });
    it('counts its assertions', () => { expect.assertions(1); });`,
  'node_modules/visits/package.json': `{ "type": "module", "main": "index.js" }`,
  'node_modules/visits/index.js': `let count = 0; export const visit = () => ++count;`,
  'tests/visits.test.ts': `
    import { expect, it } from 'vitest';
    import { visit } from 'visits';
    it('is the first visit', () => { expect(visit()).toBe(1); });`,
  'tests/leaves-global.test.ts': `
    import { it } from 'vitest';
    it('leaves a global', () => { Object.assign(globalThis, { leftBehind: 1 }); });`,
  'tests/leaves-builtin.test.ts': `
    import { it } from 'vitest';
    it('leaves a changed builtin', () => { Math.max = () => 0; });`,
  'tests/leaves-timer.test.ts': `
    import { it } from 'vitest';
    it('leaves a timer', () => {
      setTimeout(() => { Object.assign(globalThis, { leftBehind: 1 }); }, 20);
    });`,
  'tests/leaves-fake-clock.test.ts': `
    import { it, vi } from 'vitest';
    it('leaves a fake clock', () => { vi.useFakeTimers({ toFake: ['setTimeout'] }); });`,
  'tests/clean.test.ts': `
    import { expect, it } from 'vitest';
    it('starts clean', async () => {
      await new Promise((resolve) => setTimeout(resolve, 40));
      expect('leftBehind' in globalThis).toBe(false);
      expect(Math.max(1, 2)).toBe(2);
    });`,
};

const failedAt = (outcome: EvidenceOutcome, test: string | null, message: RegExp): void => {
  equal(outcome.kind, 'failed');
  ok(outcome.kind === 'failed');
  equal(outcome.test, test);
  match(outcome.message, message);
};

const measured = (tests: readonly BaselineTest[], id: string): BaselineTest & Reach => {
  const found = tests.find((each) => each.id === id);
  ok(found !== undefined && found.outcome !== 'skipped', `${id} ran`);
  return found;
};

function openProject(files: Files): { readonly project: StockProject; readonly lane: LaneClient } {
  const opened = {} as { project: StockProject; lane: LaneClient };
  const cleanUps: (() => unknown)[] = [];
  const context = { after: (work: () => unknown) => void cleanUps.unshift(work) } as never;
  before(async () => {
    opened.project = new StockProject(context, files);
    opened.lane = await opened.project.startLane(context);
  });
  after(async () => {
    for (const cleanUp of cleanUps) await cleanUp();
  });
  return opened;
}

describe('the stock worker', { skip: skipWithoutBinary, concurrency: true }, () => {
  describe('with features of the project', { concurrency: 1 }, () => {
    const opened = openProject(features);
    const cases = [
      ['tests/setup.test.ts', 'src/currency.ts', '""', 'has a currency'],
      ['tests/defined.test.ts', 'src/price.ts', 'count / __RATE__', 'uses the rate'],
      ['tests/mocked.test.ts', 'src/label.ts', '""', 'uses the mock'],
      ['tests/badge.test.ts', 'src/badge.ts', '""', 'makes an element'],
      ['tests/badge.happy-dom.test.ts', 'src/badge.ts', '""', 'makes an element'],
      ['tests/.hidden/price.test.ts', 'src/price.ts', 'undefined', 'has no price for nothing'],
    ] as const;
    for (const [testFile, module, replacement, name] of cases) {
      test(`${testFile} passes, reaches its mutant and detects it`, async () => {
        const { lane } = opened;
        const mutant = lane.mutant(module, replacement);
        const { tests, outsideTests, fileErrors } = await lane.measure(testFile);
        deepEqual(fileErrors, []);
        deepEqual(tests.map(({ id, outcome }) => [id, outcome]), [[name, 'passed']]);
        const reached = [...outsideTests.reached, ...measured(tests, name).reached];
        ok(reached.includes(mutant));
        const { outcome } = await lane.evidence(testFile, mutant);
        failedAt(outcome, name, /expected/);
        deepEqual((await lane.evidence(testFile, null)).outcome, { kind: 'passed' });
      });
    }

    test('a mocked module is not reached', async () => {
      const { lane } = opened;
      const { tests } = await lane.measure('tests/mocked.test.ts');
      const mutant = lane.mutant('src/price.ts', 'count / __RATE__');
      ok(!measured(tests, 'uses the mock').reached.includes(mutant));
    });

    test('a setup file reaches its mutants outside the tests', async () => {
      const { lane } = opened;
      const { tests, outsideTests } = await lane.measure('tests/setup.test.ts');
      const mutant = lane.mutant('src/currency.ts', '""');
      ok(outsideTests.reached.includes(mutant));
      deepEqual(measured(tests, 'has a currency').reached, []);
    });
  });

  describe('in the life of a run', { concurrency: 1 }, () => {
    const opened = openProject(lifeCycle);
    const steps = { outsideTests: 1000, tests: { 'catches each error': 50 } };

    test('an endless loop is over the step budget', async () => {
      const { lane } = opened;
      const mutant = lane.mutant('src/count.ts', 'count--');
      const reply = await lane.evidence('tests/count.test.ts', mutant, { stepBudget: steps });
      deepEqual(reply.outcome, { kind: 'over-budget', limit: 'steps' });
      equal(reply.steps, 1001);
    });

    test('a test that catches each error does not hide the overrun', async () => {
      const { lane } = opened;
      const mutant = lane.mutant('src/count.ts', 'count--');
      const reply = await lane.evidence('tests/catches.test.ts', mutant, { stepBudget: steps });
      deepEqual(reply.outcome, { kind: 'over-budget', limit: 'steps' });
      equal(reply.steps, 1051);
    });

    test('an overrun in a worker that never ends is still known', async () => {
      const { lane } = opened;
      const mutant = lane.mutant('src/count.ts', 'count--');
      const reply = await lane.evidence('tests/always-catches.test.ts', mutant, {
        stepBudget: steps,
        wallClockLimitMs: 500,
      });
      deepEqual(reply.outcome, { kind: 'over-budget', limit: 'steps' });
    });

    test('a failure in a beforeAll is a failure outside the tests', async () => {
      const { lane } = opened;
      const mutant = lane.mutant('src/age.ts', 'age > 18');
      const { tests, outsideTests } = await lane.measure('tests/hook.test.ts');
      ok(outsideTests.reached.includes(mutant));
      ok(!measured(tests, 'an adult > has a hook').reached.includes(mutant));
      const { outcome } = await lane.evidence('tests/hook.test.ts', mutant);
      failedAt(outcome, null, /not an adult/);
    });

    test('a selected test that the mutant removes is missing', async () => {
      const { lane } = opened;
      const mutant = lane.mutant('src/names.ts', '""');
      const selection = { kind: 'tests', tests: ['knows bob'] } as const;
      const reply = await lane.evidence('tests/names.test.ts', mutant, { selection });
      deepEqual(reply.outcome, { kind: 'missing-tests', tests: ['knows bob'] });
    });

    test('a worker that never ends stops at the wall-clock limit, and the lane goes on', async () => {
      const { lane } = opened;
      const mutant = lane.mutant('src/pause.ts', 'true');
      const reply = await lane.evidence('tests/pause.test.ts', mutant, { wallClockLimitMs: 500 });
      deepEqual(reply.outcome, { kind: 'over-budget', limit: 'wall-clock' });
      ok(reply.wallMs >= 500 && reply.wallMs < 5000, `${reply.wallMs}`);
      deepEqual(reply.process, { kind: 'clean' });
      deepEqual((await lane.evidence('tests/pause.test.ts', null)).outcome, { kind: 'passed' });
    });

    test('a test that vitest ends for its time is over the wall-clock limit', async () => {
      const { lane } = opened;
      const mutant = lane.mutant('src/reply.ts', 'false');
      const { outcome } = await lane.evidence('tests/reply.test.ts', mutant);
      deepEqual(outcome, { kind: 'over-budget', limit: 'wall-clock' });
    });

    test('an unhandled rejection is a failure outside the tests', async () => {
      const { lane } = opened;
      const mutant = lane.mutant('src/rejection.ts', 'true');
      const { outcome } = await lane.evidence('tests/rejection.test.ts', mutant);
      failedAt(outcome, null, /left alone/);
      deepEqual((await lane.evidence('tests/rejection.test.ts', null)).outcome, { kind: 'passed' });
    });

    test('a run stops at its first failure that is not known', async () => {
      const { lane, project } = opened;
      const order = join(project.directory, 'order.txt');
      const run = async (options: object): Promise<[EvidenceOutcome, string]> => {
        rmSync(order, { force: true });
        const mutant = lane.mutant('src/age.ts', 'age > 18');
        const { outcome } = await lane.evidence('tests/order.test.ts', mutant, options);
        return [outcome, existsSync(order) ? readFileSync(order, 'utf8') : ''];
      };
      const [red, stoppedAtRed] = await run({});
      failedAt(red, 'is red', /expected 1 to be 2/);
      equal(stoppedAtRed, 'red ');
      const [adult, stoppedAtAdult] = await run({ knownFailing: ['is red'] });
      failedAt(adult, 'is an adult', /expected false to be true/);
      equal(stoppedAtAdult, 'red adult ');
      const selection = { kind: 'tests', tests: ['comes later'] };
      const [later, ranAlone] = await run({ selection });
      deepEqual(later, { kind: 'passed' });
      equal(ranAlone, 'later ');
    });
  });

  describe('in a baseline', { concurrency: 1 }, () => {
    const opened = openProject(attribution);
    const steps = attribution['src/steps.ts']!;
    const reachedNames = ({ reached }: Reach): readonly string[] => {
      const names = reached.map((mutant) => {
        const start = opened.lane.startOf(mutant);
        const line = steps.slice(steps.lastIndexOf('\n', start), steps.indexOf('\n', start));
        return /const (\w+)/.exec(line)![1]!;
      });
      return [...new Set(names)].sort();
    };

    test('each test gets the mutants that it reaches', async () => {
      const { tests, outsideTests, concurrentGroups } = await opened.lane.measure(
        'tests/reach.test.ts',
      );
      deepEqual(reachedNames(outsideTests), ['atLoad', 'inHook']);
      deepEqual(reachedNames(measured(tests, 'group > is first')), ['afterAwait', 'inFirst']);
      deepEqual(reachedNames(measured(tests, 'is second')), ['inSecond']);
      deepEqual(tests.find(({ id }) => id === 'is skipped'), {
        id: 'is skipped',
        outcome: 'skipped',
      });
      deepEqual(concurrentGroups, []);
    });

    test('a module that loads during a test is reached outside the tests', async () => {
      const { lane } = opened;
      const atLoad = lane.mutant('src/late.ts', '1 - 1');
      const inTest = lane.mutant('src/late.ts', '""');
      const { tests, outsideTests } = await lane.measure('tests/late-module.test.ts');
      const { reached } = measured(tests, 'loads the module');
      deepEqual([outsideTests.reached.includes(atLoad), reached.includes(atLoad)], [true, false]);
      deepEqual([outsideTests.reached.includes(inTest), reached.includes(inTest)], [false, true]);
      const { outcome } = await lane.evidence('tests/late-module.test.ts', atLoad);
      failedAt(outcome, 'uses its value', /expected \+?0 to be 2/);
    });

    test('concurrent tests share the mutants of their group', async () => {
      const { tests, concurrentGroups } = await opened.lane.measure('tests/concurrent.test.ts');
      deepEqual(concurrentGroups, [['is first', 'is second']]);
      for (const id of ['is first', 'is second']) {
        deepEqual(reachedNames(measured(tests, id)), ['afterAwait', 'inFirst', 'inSecond']);
      }
      deepEqual(reachedNames(measured(tests, 'is alone')), []);
    });

    test('only a test that uses the real clock is time-sensitive', async () => {
      const { tests } = await opened.lane.measure('tests/clock.test.ts');
      deepEqual(
        tests.map((each) => [each.id, each.outcome !== 'skipped' && each.isTimeSensitive]),
        [
          ['is steady', false],
          ['waits', true],
          ['reads now', true],
          ['makes a date', true],
          ['polls', true],
          ['waits for', true],
          ['has a fake clock', false],
        ],
      );
    });

    test('only a test that starts a child process is time-sensitive', async () => {
      const { tests } = await opened.lane.measure('tests/processes.test.ts');
      deepEqual(
        tests.map((each) => [each.id, each.outcome === 'passed' && each.isTimeSensitive]),
        [
          ['is steady', false],
          ['spawns', true],
          ['awaits a file', true],
        ],
      );
    });

    test('only a test that listens on a socket is time-sensitive', async () => {
      const { tests } = await opened.lane.measure('tests/sockets.test.ts');
      deepEqual(
        tests.map((each) => [each.id, each.outcome === 'passed' && each.isTimeSensitive]),
        [
          ['is steady', false],
          ['listens', true],
          ['serves', true],
        ],
      );
    });

    test('a file that runs no test does not fail', async () => {
      const { lane } = opened;
      const atLoad = lane.mutant('src/late.ts', '1 - 1');
      const { tests, outsideTests, fileErrors } = await lane.measure('tests/planned.test.ts');
      deepEqual(fileErrors, []);
      deepEqual(tests, [
        { id: 'is planned', outcome: 'skipped' },
        { id: 'is skipped', outcome: 'skipped' },
      ]);
      ok(outsideTests.reached.includes(atLoad));
      const { outcome } = await lane.evidence('tests/planned.test.ts', atLoad);
      deepEqual(outcome, { kind: 'passed' });
    });

    test('a failure outside the body of a test is known', async () => {
      const { tests } = await opened.lane.measure('tests/failures.test.ts');
      deepEqual(
        tests.map((each) => [each.id, each.outcome === 'failed' && each.failedIn]),
        [
          ['fails in its body', 'body'],
          ['after > fails after its body', 'outside-body'],
          ['after > fails in both', 'outside-body'],
          ['before > fails before its body', 'outside-body'],
          ['counts its assertions', 'body'],
        ],
      );
    });

    test('a package starts again in each run', async () => {
      for (const _ of [1, 2]) {
        const { outcome } = await opened.lane.evidence('tests/visits.test.ts', null);
        deepEqual(outcome, { kind: 'passed' });
      }
    });

    for (const state of ['global', 'builtin', 'timer', 'fake-clock']) {
      test(`a ${state} that a test file leaves does not reach the next run`, async () => {
        const { lane } = opened;
        const left = await lane.evidence(`tests/leaves-${state}.test.ts`, null);
        deepEqual(left.outcome, { kind: 'passed' });
        const next = await lane.evidence('tests/clean.test.ts', null, { wallClockLimitMs: 3000 });
        deepEqual(next.outcome, { kind: 'passed' });
      });
    }
  });

  test('test.projects: one file runs as separate specs per project with visit snapshots', async (context) => {
    const project = new StockProject(context, {
      'vitest.config.ts': `
        const inProject = (name, unit, setupFiles) => ({
          define: { __UNIT__: JSON.stringify(unit) },
          test: { name, setupFiles, include: ['tests/*.test.ts'] },
        });
        export default { test: { projects: [
          inProject('small', 'g', []), inProject('large', 'kg', ['./tests/setup.ts']),
        ] } };`,
      'src/weight.ts': `
        declare const __UNIT__: string;
        export const weight = (count: number) => (__UNIT__ === 'kg' ? count * 2 : count);`,
      'src/large.ts': `export const isLarge = () => true;`,
      'tests/setup.ts': `
        import { isLarge } from '../src/large';
        Object.assign(globalThis, { isLarge: isLarge() });`,
      'tests/weight.test.ts': `
        import { expect, it } from 'vitest';
        import { weight } from '../src/weight';
        declare const __UNIT__: string;
        it('weighs', () => { expect(weight(3)).toBe(__UNIT__ === 'kg' ? 6 : 3); });`,
    });
    const lane = await project.startLane(context);
    const large = await lane.measure('tests/weight.test.ts', 'large');
    const small = await lane.measure('tests/weight.test.ts', 'small');
    deepEqual(large.tests.map(({ id }) => id), ['weighs']);
    deepEqual(small.tests.map(({ id }) => id), ['weighs']);
    const doubled = lane.mutant('src/weight.ts', 'count / 2');
    const largeFlag = lane.mutant('src/large.ts', 'false');
    const nothing = lane.mutant('src/weight.ts', 'undefined');
    ok(measured(large.tests, 'weighs').reached.includes(doubled));
    ok(!measured(small.tests, 'weighs').reached.includes(doubled));
    ok(large.outsideTests.reached.includes(largeFlag));
    ok(!small.outsideTests.reached.includes(largeFlag));
    failedAt(
      (await lane.evidence('tests/weight.test.ts', doubled, {}, 'large')).outcome,
      'weighs',
      /expected 1.5 to be 6/,
    );
    deepEqual((await lane.evidence('tests/weight.test.ts', doubled, {}, 'small')).outcome, {
      kind: 'passed',
    });
    failedAt(
      (await lane.evidence('tests/weight.test.ts', nothing, {}, 'small')).outcome,
      'weighs',
      /expected undefined to be 3/,
    );
    const largeVisit = await lane.visit(
      'tests/weight.test.ts',
      [{ mutant: doubled }, { mutant: largeFlag }],
      'large',
    );
    equal(largeVisit.trials[0]!.outcome.kind, 'failed');
    equal(largeVisit.trials[1]!.outcome.kind, 'passed');
    const smallVisit = await lane.visit(
      'tests/weight.test.ts',
      [{ mutant: doubled }, { mutant: nothing }],
      'small',
    );
    equal(smallVisit.trials[0]!.outcome.kind, 'passed');
    equal(smallVisit.trials[1]!.outcome.kind, 'failed');
  });

  test('a globalSetup file that reaches mutants is not supported', async (context) => {
    const project = new StockProject(context, {
      'vitest.config.ts': `export default { test: { globalSetup: ['./tests/global.ts'] } };`,
      'src/port.ts': `export const port = () => 1 + 2;`,
      'tests/global.ts': `
        import { port } from '../src/port';
        export default () => { port(); };`,
      'tests/port.test.ts': `
        import { expect, it } from 'vitest';
        import { port } from '../src/port';
        it('has a port', () => { expect(port()).toBe(3); });`,
    });
    const lane = await project.startLane(context);
    const { outcome } = await lane.baselineReply('tests/port.test.ts');
    ok(outcome.kind === 'unsupported');
    match(outcome.reason, /globalSetup/);
  });

  test('a lane writes nothing in the project', async (context) => {
    const project = new StockProject(context, features);
    mkdirSync(join(project.root, 'node_modules/.vite-temp'));
    const stateBefore = directoryState(project.root);
    const lane = await project.startLane(context);
    await lane.measure('tests/defined.test.ts');
    await lane.evidence('tests/defined.test.ts', lane.mutant('src/price.ts', 'count / __RATE__'));
    await lane.client.stop();
    deepEqual(directoryState(project.root), stateBefore);
  });

  describe('in a batch', { concurrency: 1 }, () => {
    test('evaluates killed, survived, and over-budget mutants in one file load', async (context) => {
      const project = new StockProject(context, {
        'vitest.config.ts': `export default { test: { environment: 'node' } };`,
        'src/math.ts': `
          export const add = (a: number, b: number) => a + b;
          export const unusedBranch = (x: number) => (x > 0 ? x : 0);
          export const loop = (n: number) => {
            let total = 0;
            for (let i = 0; i < n; i++) total += i;
            return total;
          };`,
        'tests/math.test.ts': `
          import { expect, it } from 'vitest';
          import { add, loop, unusedBranch } from '../src/math';
          let loads = Number(Reflect.get(globalThis, '__batchLoads') ?? 0) + 1;
          Object.assign(globalThis, { __batchLoads: loads });
          it('adds', () => { expect(add(2, 3)).toBe(5); expect(loads).toBe(1); });
          it('keeps positive', () => { expect(unusedBranch(1)).toBe(1); });
          it('sums', () => { expect(loop(4)).toBe(6); });`,
      });
      const lane = await project.startLane(context);
      const killed = lane.mutant('src/math.ts', 'a - b');
      const survived = lane.mutant('src/math.ts', 'x >= 0');
      const endless = lane.mutant('src/math.ts', 'i--');
      const reply = await lane.evidenceBatch('tests/math.test.ts', [
        { mutant: killed, selection: { kind: 'tests', tests: ['adds'] } },
        { mutant: survived, selection: { kind: 'tests', tests: ['keeps positive'] } },
        {
          mutant: endless,
          selection: { kind: 'tests', tests: ['sums'] },
          stepBudget: { outsideTests: 100, tests: { sums: 50 } },
        },
      ]);
      equal(reply.results.length, 3);
      const [first, second, third] = reply.results;
      ok(first?.outcome?.kind === 'failed');
      equal(first.outcome.test, 'adds');
      deepEqual(second?.outcome, { kind: 'passed' });
      deepEqual(third?.outcome, { kind: 'over-budget', limit: 'steps' });
    });

    test('discards suspected kills after state poisoning so they fall back cleanly', async (context) => {
      const project = new StockProject(context, {
        'vitest.config.ts': `export default { test: { environment: 'node' } };`,
        'src/poison.ts': `
          let poisoned = 0;
          export const check = (flag: number) => {
            if (flag > 0) poisoned = 1;
            return poisoned;
          };
          export const innocent = (x: number) => x + 1;`,
        'tests/poison.test.ts': `
          import { expect, it } from 'vitest';
          import { check, innocent } from '../src/poison';
          it('stays clean', () => {
            expect(check(0)).toBe(0);
            expect(innocent(1)).toBe(2);
          });`,
      });
      const lane = await project.startLane(context);
      const poisoner = lane.mutant('src/poison.ts', 'flag >= 0');
      const victim = lane.mutant('src/poison.ts', 'x - 1');
      const reply = await lane.evidenceBatch('tests/poison.test.ts', [
        { mutant: poisoner, selection: { kind: 'tests', tests: ['stays clean'] } },
        { mutant: victim, selection: { kind: 'tests', tests: ['stays clean'] } },
      ]);
      const [first, second] = reply.results;
      ok(first?.outcome?.kind === 'failed');
      equal(second?.outcome, null);
    });
  });
});
