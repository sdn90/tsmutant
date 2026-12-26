import { deepEqual, equal, match, ok } from 'node:assert/strict';
import { join } from 'node:path';
import { after, before, describe, test } from 'node:test';

import type { BaselineTest, CompletedBaseline, EvidenceOutcome, Reach } from '../protocol.ts';
import { choosePool, projectPool } from '../stock/pool/choose-pool.ts';
import { openVitest } from '../stock/instance.ts';
import { filesBelow, skipWithoutBinary, StockProject } from './stock-lane-project.ts';
import type { Files, LaneClient } from './stock-lane-project.ts';

const fixture = filesBelow(join(import.meta.dirname, 'workers-pool/fixture'));

const withMoreTests: Files = {
  ...fixture,
  'tests/always-catches.test.ts': `
    import { it } from 'vitest';
    import { countTo } from '../src/count';
    const untilItReturns = new Function('work', 'for (;;) { try { work(); return; } catch {} }');
    it('tries again', () => { untilItReturns(() => countTo(3)); });`,
  'tests/clock.test.ts': `
    import { expect, it, vi } from 'vitest';
    const pause = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
    it('is steady', () => { expect(new Date(0).getTime()).toBe(0); });
    it('waits', async () => { await pause(1); });
    it('waits in the scheduler', async () => { await scheduler.wait(1); });
    it('reads now', () => { Date.now(); });
    it('reads the precise time', () => { performance.now(); });
    it('polls', async () => { await expect.poll(() => 1).toBe(1); });
    it('has a fake clock', async () => {
      vi.useFakeTimers();
      const waited = pause(1000);
      await vi.advanceTimersByTimeAsync(1000);
      await waited;
      vi.useRealTimers();
    });`,
  'tests/sleeps.test.ts': `
    import { it } from 'vitest';
    it('sleeps', () => new Promise((resolve) => setTimeout(resolve, 1500)));`,
  'tests/named-timer.test.ts': `
    import { setTimeout as pause } from 'node:timers/promises';
    import { it } from 'vitest';
    it('waits', async () => { await pause(1); });
    it('does not wait', () => {});`,
};

const measured = ({ tests }: CompletedBaseline, id: string): BaselineTest & Reach => {
  const found = tests.find((each) => each.id === id);
  ok(found !== undefined && found.outcome !== 'skipped', `${id} ran`);
  return found;
};

const failedAt = (outcome: EvidenceOutcome, test: string | null, message: RegExp): void => {
  ok(outcome.kind === 'failed', JSON.stringify(outcome));
  equal(outcome.test, test);
  match(outcome.message, message);
};

describe('the Cloudflare Workers pool', { skip: skipWithoutBinary, concurrency: true }, () => {
  describe('on the fixture', { concurrency: 1 }, () => {
    let lane: LaneClient;
    const cleanUps: (() => unknown)[] = [];
    before(async () => {
      const context = { after: (work: () => unknown) => void cleanUps.unshift(work) } as never;
      lane = await new StockProject(context, withMoreTests).startLane(context);
    });
    after(async () => {
      for (const cleanUp of cleanUps) await cleanUp();
    });

    const killed = [
      ['tests/worker.test.ts', 'src/price.ts', 'count / 3', 'serves a price'],
      ['tests/worker.test.ts', 'src/rates.ts', '4 - 1', 'serves the shipping rate'],
      ['tests/storage.test.ts', 'src/notes.ts', 'keys.length - 1', 'adds the first note'],
      ['tests/storage.test.ts', 'src/orders.ts', 'cents + 1', 'adds the first order'],
      ['tests/storage.test.ts', 'src/doubled.ts', 'amount / 2', 'counts in a Durable Object'],
      ['tests/label.test.ts', 'src/label.ts', '``', 'uses the mocked currency'],
      ['tests/setup.test.ts', 'src/region.ts', '""', 'has a region'],
    ] as const;
    for (const [testFile, module, replacement, name] of killed) {
      test(`${name}: detects ${replacement} in ${module}`, async () => {
        const mutant = lane.mutant(module, replacement);
        const baseline = await lane.measure(testFile);
        deepEqual(baseline.fileErrors, []);
        const reached = [...baseline.outsideTests.reached, ...measured(baseline, name).reached];
        ok(reached.includes(mutant));
        failedAt((await lane.evidence(testFile, mutant)).outcome, name, /expected/);
      });
    }

    test('a module that loads during a test is reached outside the tests', async () => {
      const mutant = lane.mutant('src/rates.ts', '4 - 1');
      const baseline = await lane.measure('tests/worker.test.ts');
      ok(baseline.outsideTests.reached.includes(mutant));
      ok(!measured(baseline, 'serves a price').reached.includes(mutant));
    });

    test('a mocked module and an unused module are not reached', async () => {
      const { tests, outsideTests } = await lane.measure('tests/label.test.ts');
      const reached = [outsideTests, ...tests.map((each) => each as Reach)].flatMap(
        (each) => each.reached,
      );
      ok(!reached.includes(lane.mutant('src/currency.ts', '""')));
      ok(!reached.includes(lane.mutant('src/unused.ts', 'value + 1')));
    });

    test('an endless loop is over the step budget', async () => {
      const mutant = lane.mutant('src/count.ts', 'count--');
      const stepBudget = { outsideTests: 1000, tests: { 'catches each error': 50 } };
      for (const testFile of ['tests/count.test.ts', 'tests/catches.test.ts']) {
        const { outcome } = await lane.evidence(testFile, mutant, { stepBudget });
        deepEqual(outcome, { kind: 'over-budget', limit: 'steps' });
      }
    });

    test('an overrun in a workerd that never ends is still known', async () => {
      const reply = await lane.evidence(
        'tests/always-catches.test.ts',
        lane.mutant('src/count.ts', 'count--'),
        { stepBudget: { outsideTests: 1000, tests: {} }, wallClockLimitMs: 500 },
      );
      deepEqual(reply.outcome, { kind: 'over-budget', limit: 'steps' });
      deepEqual(reply.process, { kind: 'clean' });
    });

    test('a workerd that never ends stops at the wall-clock limit, and the lane goes on', async () => {
      const mutant = lane.mutant('src/pause.ts', 'true');
      const reply = await lane.evidence('tests/pause.test.ts', mutant, { wallClockLimitMs: 500 });
      deepEqual(reply.outcome, { kind: 'over-budget', limit: 'wall-clock' });
      ok(reply.wallMs >= 500 && reply.wallMs < 5000, `${reply.wallMs}`);
      deepEqual(reply.process, { kind: 'clean' });
      deepEqual((await lane.evidence('tests/pause.test.ts', null)).outcome, { kind: 'passed' });
    });

    test('what one run stores in KV, D1 or a Durable Object does not reach the next run', async () => {
      for (const mutant of [null, lane.mutant('src/orders.ts', 'cents + 1'), null, null]) {
        const { outcome } = await lane.evidence('tests/storage.test.ts', mutant);
        equal(outcome.kind, mutant === null ? 'passed' : 'failed');
      }
    });

    test('a test that uses the real clock is time-sensitive', async () => {
      const { tests } = await lane.measure('tests/clock.test.ts');
      deepEqual(
        tests.map((each) => [each.id, each.outcome === 'passed' && each.isTimeSensitive]),
        [
          ['is steady', false],
          ['waits', true],
          ['waits in the scheduler', true],
          ['reads now', true],
          ['reads the precise time', true],
          ['polls', true],
          ['has a fake clock', false],
        ],
      );
    });

    test('each test is time-sensitive in a file that loads a module of the runtime', async () => {
      for (const testFile of ['tests/named-timer.test.ts', 'tests/worker.test.ts']) {
        const { tests } = await lane.measure(testFile);
        ok(tests.every((each) => each.outcome === 'passed' && each.isTimeSensitive), testFile);
      }
    });

    test('a run whose processor time is not known counts as busy', async () => {
      const reply = await lane.baselineReply('tests/sleeps.test.ts');
      ok(reply.cpuMs >= reply.wallMs, `${reply.cpuMs} of ${reply.wallMs}`);
    });
  });

  test('project code in an auxiliary Worker is not supported', async (context) => {
    const project = new StockProject(context, {
      ...fixture,
      'src/tax.js': `export default { fetch: () => new Response(String(1 + 2)) };`,
      'vitest.config.ts': `
        import { cloudflareTest } from '@cloudflare/vitest-plugin';
        export default { plugins: [cloudflareTest({
          main: './src/index.ts',
          miniflare: {
            compatibilityDate: '2026-12-01',
            serviceBindings: { TAX: 'tax' },
            workers: [{ name: 'tax', modules: true, scriptPath: './src/tax.js' }],
          },
        })] };`,
    });
    const lane = await project.startLane(context);
    const { outcome } = await lane.baselineReply('tests/count.test.ts');
    ok(outcome.kind === 'unsupported', JSON.stringify(outcome));
    match(outcome.reason, /^UninstrumentedModules: .*\n.*src\/tax\.js$/);
  });
});

test('choosePool names the reason for the stock pool of Cloudflare', async (context) => {
  const { root } = new StockProject(context, fixture);
  const { node, vitest } = await openVitest(root, []);
  context.after(() => vitest.close());
  const [project] = vitest.projects;
  deepEqual(await choosePool(project!, projectPool(node, project!)), {
    kind: 'stock',
    reason: 'a new workerd for each run keeps bindings, storage and global values apart',
    vitest: 'usable',
  });
});

test('a test file in the Cloudflare pool can load each module', (context) => {
  const project = new StockProject(context, fixture);
  equal(project.importedBy('tests/worker.test.ts'), 'unknown');
});
