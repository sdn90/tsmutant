import { deepEqual, equal, match, ok } from 'node:assert/strict';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { resolveProjectSettings } from '../settings/vitest-config.ts';
import { specModule, startFixture } from './fixture-project.ts';

const clean = { kind: 'clean' };
const passed = { kind: 'passed' };

test('a setup file runs before the spec in each run, and its mutants are reached and killed', async (context) => {
  const { client, evidence, trace } = await startFixture(
    context,
    {
      'state.ts': {
        baseline: `__tsmutant.reach?.(1); Object.assign(__vite_ssr_exports__, { state: { count: 1 } });`,
        mutant: `Object.assign(__vite_ssr_exports__, { state: { count: __tsmutant.active === 1 ? 2 : 1 } });`,
      },
      'setup.ts': specModule(
        `const { state } = await __vite_ssr_import__('./state.ts');
         trace('setup');
         state.countAtSetup = state.count;
         beforeEach(() => { trace('hook of setup'); });`,
        ['./state.ts'],
      ),
      'count.spec.ts': specModule(
        `const { state } = await __vite_ssr_import__('./state.ts');
         trace('spec');
         it('sees the state', () => { trace('test'); expect(state.countAtSetup).toBe(1); });`,
        ['./state.ts'],
      ),
    },
    { setupFiles: ['setup.ts'] },
  );
  const events = ['setup', 'spec', 'hook of setup', 'test'];

  const { outcome, process } = await client.baseline(0);
  ok(outcome.kind === 'completed');
  deepEqual(
    outcome.tests.map((result) => result.outcome),
    ['passed'],
  );
  deepEqual(outcome.outsideTests.reached, [1]);
  deepEqual(process, clean);

  const killed = await evidence('count.spec.ts', 1);
  ok(killed.outcome.kind === 'failed');
  equal(killed.outcome.test, 'sees the state');
  match(killed.outcome.message, /expected 2 to be 1/);
  deepEqual((await evidence('count.spec.ts', 2)).outcome, passed);
  deepEqual(trace(), [...events, ...events, ...events]);
});

const waitingSetup = (name: string): string =>
  `trace('${name} starts'); await Promise.resolve(); trace('${name} ends');`;

for (const [setupFileOrder, events] of [
  ['list', ['a starts', 'a ends', 'b starts', 'b ends', 'spec']],
  ['parallel', ['a starts', 'b starts', 'a ends', 'b ends', 'spec']],
] as const) {
  test(`setup files start in ${setupFileOrder} order and end before the spec`, async (context) => {
    const { client, trace } = await startFixture(
      context,
      {
        'a.ts': { baseline: waitingSetup('a') },
        'b.ts': { baseline: waitingSetup('b') },
        'order.spec.ts': specModule(`trace('spec'); it('a', () => {});`),
      },
      { setupFiles: ['a.ts', 'b.ts'], setupFileOrder },
    );
    equal((await client.baseline(0)).outcome.kind, 'completed');
    deepEqual(trace(), events);
  });
}

test('a setup file runs again when an earlier setup file imported it', async (context) => {
  const { client, trace } = await startFixture(
    context,
    {
      'first.ts': {
        imports: ['./second.ts'],
        baseline: `await __vite_ssr_import__('./second.ts'); trace('first');`,
      },
      'second.ts': { baseline: `trace('second');` },
      'twice.spec.ts': specModule(`it('a', () => {});`),
    },
    { setupFiles: ['first.ts', 'second.ts'] },
  );
  equal((await client.baseline(0)).outcome.kind, 'completed');
  deepEqual(trace(), ['second', 'first', 'second']);
});

test('an unsupported API in a setup file marks the test file', async (context) => {
  const { client, evidence } = await startFixture(
    context,
    {
      'setup.ts': specModule(`vi.mock('./a.ts');`),
      'a.spec.ts': specModule(`it('a', () => {});`),
    },
    { setupFiles: ['setup.ts'] },
  );
  const expected = { kind: 'unsupported', reason: 'vi.mock' };
  const baseline = await client.baseline(0);
  deepEqual([baseline.outcome, baseline.process], [expected, clean]);
  deepEqual((await evidence('a.spec.ts', 1)).outcome, expected);
});

function projectDirectory(context: TestContext): string {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-setup-files-')));
  context.after(() => rmSync(root, { recursive: true }));
  mkdirSync(join(root, 'node_modules'));
  symlinkSync(
    join(import.meta.dirname, '../node_modules/vitest'),
    join(root, 'node_modules/vitest'),
  );
  writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
  return root;
}

function writeProjectFile(root: string, name: string, text = ''): void {
  mkdirSync(dirname(join(root, name)), { recursive: true });
  writeFileSync(join(root, name), text);
}

test('the settings hold the real paths of the setup files in their order', async (context) => {
  const root = projectDirectory(context);
  const names = ['z.ts', 'a.mts', 'b.js', 'c.mjs', 'd.jsx', 'e.tsx'];
  for (const name of names) writeProjectFile(root, `tests/${name}`);
  symlinkSync(join(root, 'tests/z.ts'), join(root, 'link.ts'));
  const listed = ['./link.ts', ...names.slice(1).map((name) => `./tests/${name}`)];
  const settingsWith = (test: object) => {
    writeProjectFile(root, 'vitest.config.ts', `export default ${JSON.stringify({ test })};`);
    return resolveProjectSettings(root);
  };

  const inList = await settingsWith({ setupFiles: listed });
  deepEqual(
    inList.setupFiles,
    names.map((name) => join(root, 'tests', name)),
  );
  deepEqual([inList.setupFileOrder, inList.projectRefusal], ['list', null]);

  const inParallel = await settingsWith({
    setupFiles: './link.ts',
    sequence: { setupFiles: 'parallel' },
  });
  deepEqual(inParallel.setupFiles, [join(root, 'tests/z.ts')]);
  equal(inParallel.setupFileOrder, 'parallel');
});

test('a setup file that is not a script of the project sends the project to stock vitest', async (context) => {
  const root = projectDirectory(context);
  const outside = projectDirectory(context);
  writeProjectFile(root, 'setup.ts');
  writeProjectFile(root, 'setup.cjs');
  writeProjectFile(root, 'node_modules/tool/setup.js');
  writeProjectFile(outside, 'setup.ts');
  symlinkSync(join(outside, 'setup.ts'), join(root, 'linked.ts'));
  for (const refused of [
    './missing.ts',
    './setup.cjs',
    './node_modules/tool/setup.js',
    join(outside, 'setup.ts'),
    './linked.ts',
  ]) {
    const config = { test: { setupFiles: ['./setup.ts', refused] } };
    writeProjectFile(root, 'vitest.config.ts', `export default ${JSON.stringify(config)};`);
    const { projectRefusal, unsupported, setupFiles } = await resolveProjectSettings(root);
    const reason = 'project setting: setupFiles';
    deepEqual(
      { projectRefusal, unsupported, setupFiles },
      { projectRefusal: reason, unsupported: [reason], setupFiles: [] },
      refused,
    );
  }
});
