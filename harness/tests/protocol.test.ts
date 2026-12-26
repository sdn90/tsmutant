import { deepEqual, equal, ok, rejects, throws } from 'node:assert/strict';
import { test } from 'node:test';

import { parseManifest } from '../build/manifest.ts';
import { MalformedInput } from '../parse.ts';
import { parseCommand } from '../protocol.ts';
import { specModule, startFixture } from './fixture-project.ts';

const evidence = {
  kind: 'evidence',
  request: 1,
  file: 0,
  mutant: 1,
  selection: { kind: 'tests', tests: ['a'] },
  knownFailing: ['a'],
  stepBudget: { outsideTests: 0, tests: { a: 1 } },
  timerBudget: { outsideTests: 0, tests: { a: 1 } },
  wallClockLimitMs: 1,
};

test('a command that is not complete and exact is refused', () => {
  for (const complete of [evidence, { ...evidence, mutant: null }]) {
    deepEqual(parseCommand(JSON.stringify(complete)), complete);
  }
  for (const change of [
    { kind: 'other' },
    { mutant: 0 },
    { mutant: 1.5 },
    { mutant: '1' },
    { mutant: undefined },
    { selection: { kind: 'tests', tests: [] } },
    { selection: { kind: 'tests' } },
    { selection: undefined },
    { knownFailing: undefined },
    { knownFailing: [1] },
    { stepBudget: 1 },
    { stepBudget: { outsideTests: -1, tests: {} } },
    { timerBudget: { outsideTests: -1, tests: {} } },
    { timerBudget: { outsideTests: 0, tests: { a: '1' } } },
    { wallClockLimitMs: 0 },
    { file: null },
  ]) {
    const line = JSON.stringify({ ...evidence, ...change });
    throws(() => parseCommand(line), MalformedInput, line);
  }
  throws(() => parseCommand('{'), MalformedInput);
});

test('a manifest that names an unknown module is refused', () => {
  const module = { id: '/a.ts', baseline: 'a.js', mutant: 'a.js', dependencies: [], mutants: null };
  const manifest = (change: object) =>
    JSON.stringify({ root: '/', modules: [module], testFiles: [], mutants: [], ...change });
  equal(parseManifest(manifest({}), '/build').modules.get('/a.ts')?.buildFiles.mutant, '/build/a.js');
  const dependencies = [{ specifier: './b.ts', module: '/b.ts' }];
  for (const change of [
    { modules: [{ ...module, dependencies }] },
    { testFiles: [{ id: 0, module: '/b.ts' }] },
  ]) {
    throws(() => parseManifest(manifest(change), '/build'), MalformedInput);
  }
});

test('a request for an unknown mutant stops the worker instead of passing', async (context) => {
  const { evidence: run } = await startFixture(context, {
    'a.spec.ts': specModule(`it('a', () => {});`),
  });
  await rejects(run('a.spec.ts', 11), /The build has no mutant 11/);
});

test('test output on stdout and process.exit do not disturb the protocol', async (context) => {
  const { evidence: run } = await startFixture(context, {
    'loud.spec.ts': specModule(`it('writes', () => { console.log('{"kind":"evidence"}'); });`),
    'exit.spec.ts': specModule(`it('exits', () => { process.exit(0); });`),
  });
  equal((await run('loud.spec.ts', 1)).outcome.kind, 'passed');
  equal((await run('exit.spec.ts', 1)).outcome.kind, 'failed');
});

test('text with a lone surrogate leaves the worker well formed, and its test can be selected', async (context) => {
  const { client, evidence: run, fileNumber } = await startFixture(context, {
    'emoji.spec.ts': specModule(`
      it('half \\ud83d', () => { if (__tsmutant.active === 1) throw new Error('cut \\ud83d'); });
      it('other', () => { throw new Error('not selected'); });`),
  });
  const { outcome } = await client.baseline(fileNumber('emoji.spec.ts'));
  ok(outcome.kind === 'completed');
  const [half] = outcome.tests;
  equal(half?.id, 'half \ufffd');
  const selection = { kind: 'tests', tests: ['half \ufffd'] } as const;
  deepEqual((await run('emoji.spec.ts', 1, { selection })).outcome, {
    kind: 'failed',
    test: 'half \ufffd',
    message: 'Error: cut \ufffd',
  });
  equal((await run('emoji.spec.ts', 2, { selection })).outcome.kind, 'passed');
});
