import { deepEqual, equal, ok } from 'node:assert/strict';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import type { InlineConfig, TestProject } from 'vitest/node';

import { choosePool } from '../stock/pool/choose-pool.ts';
import type { PoolChoice } from '../stock/pool/choose-pool.ts';
import { runSpec } from '../stock/pool/spec-run.ts';
import type { SpecRun } from '../stock/pool/spec-run.ts';
import { forkWorkerExecArgv, loadForkAddon } from '../stock/snapshot/fork.ts';
import { vitestDirectory } from '../vitest/location.ts';

import './kept-worker/provided.ts';

const fixtureRoot = join(import.meta.dirname, 'kept-worker');
const pause = (ms: number): Promise<void> => new Promise((done) => setTimeout(done, ms));

type VitestNode = typeof import('vitest/node');

interface Lane {
  readonly project: TestProject;
  readonly run: (spec: string, round?: number) => Promise<SpecRun>;
}

async function openLane(
  context: Pick<TestContext, 'after'>,
  settings: InlineConfig = {},
): Promise<Lane> {
  const cacheDir = mkdtempSync(join(tmpdir(), 'tsmutant-fork-pool-'));
  const vitestNode: VitestNode = await import(
    pathToFileURL(join(vitestDirectory(fixtureRoot), 'dist/node.js')).href
  );
  const vitest = await vitestNode.createVitest(
    'test',
    {
      root: fixtureRoot,
      config: false,
      watch: false,
      reporters: [{}],
      cache: false,
      maxWorkers: 1,
      update: 'none',
      provide: { round: 1 },
      server: { deps: { external: [/\/kept-worker\/packages\//] } },
      pool: 'forks',
      ...settings,
    },
    { cacheDir },
  );
  const project = vitest.getRootProject();
  context.after(async () => {
    await vitest.close();
    rmSync(cacheDir, { recursive: true, force: true });
    process.exitCode = 0;
  });
  return {
    project,
    run(spec, round = 1) {
      project.provide('round', round);
      return runSpec(project.createSpecification(resolve(fixtureRoot, spec)));
    },
  };
}

async function openOwnedLane(
  context: Pick<TestContext, 'after'>,
  settings: InlineConfig = {},
): Promise<Lane & { readonly choice: Extract<PoolChoice, { readonly kind: 'owned-fork' }> }> {
  const lane = await openLane(context, settings);
  const choice = await choosePool(lane.project);
  ok(choice.kind === 'owned-fork', choice.kind === 'stock' ? choice.reason : '');
  return { ...lane, choice };
}

function observe(run: SpecRun): object {
  const unhandled = run.unhandledErrors.map((error) => Reflect.get(Object(error), 'message'));
  if (run.kind === 'interrupted') return { kind: run.kind, cause: run.cause, unhandled };
  const { testModule } = run;
  return {
    state: testModule.state(),
    loadErrors: testModule.errors().map(({ message }) => message),
    tests: [...testModule.children.allTests()].map((item) => ({
      name: item.fullName,
      state: item.result().state,
      errors: item.result().errors?.map(({ message }) => message),
      meta: item.meta(),
    })),
    unhandled,
  };
}

const nodeSpecs = [
  'basket.spec.ts',
  'timers.spec.ts',
  'rates.spec.ts',
  'required-and-imported.spec.ts',
  'mock.spec.ts',
  'mock-factory.spec.ts',
  'automock.spec.ts',
  'snapshot.spec.ts',
  'concurrent.spec.ts',
  'leaves-state.spec.ts',
  'starts-processes.spec.ts',
  'stays.spec.ts',
  'late.spec.ts',
  'late-import.spec.ts',
];

const pageSpecs: Readonly<Record<string, readonly string[]>> = {
  jsdom: ['jsdom-page.spec.ts', 'jsdom-react.spec.ts'],
  'happy-dom': ['happy-dom-page.spec.ts', 'happy-dom-react.spec.ts'],
};

function normalizeThreadArgv(observed: object): object {
  const record = observed as {
    readonly tests?: readonly { readonly name: string; readonly meta?: Record<string, unknown> }[];
  };
  if (!Array.isArray(record.tests)) return observed;
  const hidden = new Set(forkWorkerExecArgv);
  return {
    ...record,
    tests: record.tests.map((entry) => {
      if (!entry.name.endsWith('starts a thread') || entry.meta === undefined) return entry;
      const answers = entry.meta['answers'];
      if (!Array.isArray(answers)) return entry;
      return {
        ...entry,
        meta: {
          ...entry.meta,
          answers: answers.map((answer: unknown) => {
            if (typeof answer !== 'object' || answer === null) return answer;
            const execArgv = Reflect.get(answer, 'execArgv');
            if (!Array.isArray(execArgv)) return answer;
            return {
              ...answer,
              execArgv: execArgv.filter((flag: unknown) => typeof flag !== 'string' || !hidden.has(flag)),
            };
          }),
        },
      };
    }),
  };
}

test('OwnedForkPool reuses one template and matches stock forks across node specs', async (t) => {
  if (loadForkAddon() === null) {
    t.skip('fork addon unavailable in this environment');
    return;
  }
  const stock = await openLane(t);
  const owned = await openOwnedLane(t);
  for (const [index, spec] of nodeSpecs.entries()) {
    const round = index + 1;
    const expected = observe(await stock.run(spec, round));
    const actual = observe(await owned.run(spec, round));
    deepEqual(
      spec === 'starts-processes.spec.ts' ? normalizeThreadArgv(actual) : actual,
      expected,
      `${spec} round ${round}`,
    );
  }
  equal(owned.choice.pool.templatesSpawned, 1);
  equal(owned.choice.pool.runsStarted, nodeSpecs.length);
});

for (const [environment, specs] of Object.entries(pageSpecs)) {
  test(`OwnedForkPool matches stock forks in ${environment}`, async (t) => {
    if (loadForkAddon() === null) {
      t.skip('fork addon unavailable in this environment');
      return;
    }
    const execArgv = environment === 'jsdom' ? ['--no-experimental-webstorage'] : [];
    const stock = await openLane(t, { environment, globals: true, execArgv });
    const owned = await openOwnedLane(t, { environment, globals: true, execArgv });
    for (const [index, spec] of specs.entries()) {
      const round = index + 1;
      deepEqual(observe(await owned.run(spec, round)), observe(await stock.run(spec, round)), spec);
    }
    equal(owned.choice.pool.templatesSpawned, 1);
  });
}

test('OwnedForkPool keeps runs isolated even when isolate is false', async (t) => {
  if (loadForkAddon() === null) {
    t.skip('fork addon unavailable in this environment');
    return;
  }
  const owned = await openOwnedLane(t, { isolate: false });
  const first = await owned.run('loads.spec.ts', 1);
  const second = await owned.run('loads.spec.ts', 2);
  ok(first.kind === 'finished' && second.kind === 'finished');
  const firstMeta = [...first.testModule.children.allTests()][0]!.meta() as Record<string, unknown>;
  const secondMeta = [...second.testModule.children.allTests()][0]!.meta() as Record<string, unknown>;
  equal(firstMeta['roundAtLoad'], 1);
  equal(secondMeta['roundAtLoad'], 2);
  equal(owned.choice.pool.templatesSpawned, 1);
});

test('OwnedForkPool terminates endless loops via cancelCurrentRun and killCurrent', async (t) => {
  if (loadForkAddon() === null) {
    t.skip('fork addon unavailable in this environment');
    return;
  }
  const owned = await openOwnedLane(t);
  const before = observe(await owned.run('endless.spec.ts', 1));

  const canceledRun = owned.run('endless.spec.ts', 3);
  await pause(300);
  await owned.project.vitest.cancelCurrentRun('keyboard-input');
  const canceled = await canceledRun;
  equal(canceled.kind, 'interrupted');
  deepEqual(observe(await owned.run('endless.spec.ts', 1)), before);

  const killedRun = owned.run('endless.spec.ts', 2);
  await pause(300);
  await owned.choice.pool.killCurrent();
  const killed = await killedRun;
  equal(killed.kind, 'interrupted');
  deepEqual(observe(await owned.run('endless.spec.ts', 1)), before);
});

for (const pool of ['threads', 'vmThreads', 'vmForks'] as const) {
  test(`choosePool falls back cleanly for ${pool}`, async (t) => {
    const lane = await openLane(t, { pool });
    const choice = await choosePool(lane.project);
    equal(choice.kind, 'stock');
    if (choice.kind === 'stock') {
      equal(choice.reason, `the pool ${pool} cannot use the owned fork worker`);
      equal(choice.vitest, 'usable');
    }
  });
}
