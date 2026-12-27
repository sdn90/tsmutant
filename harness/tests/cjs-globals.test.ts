import { deepEqual, equal } from 'node:assert/strict';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { specModule, startFixture } from './fixture-project.ts';

type FixtureModules = Parameters<typeof startFixture>[1];

async function expectPassingSpec(context: TestContext, modules: FixtureModules): Promise<void> {
  const { client, evidence } = await startFixture(context, modules);
  const baseline = await client.baseline(0);
  deepEqual(baseline.process, { kind: 'clean' });
  deepEqual(
    baseline.outcome.kind === 'completed' && baseline.outcome.tests.map(({ outcome }) => outcome),
    ['passed'],
  );
  equal((await evidence('a.spec.ts', null)).outcome.kind, 'passed');
}

const refusalReasons: Readonly<Record<string, string>> = {
  [`require('./helper.ts')`]: 'require of project module "./helper.ts"',
  [`require(['./', 'other.ts'].join(''))`]: 'require of the computed specifier "./other.ts"',
  [`require(1)`]: 'require of a non-string specifier',
  [`require('./style.css')`]: 'require of "./style.css": is not a script',
  [`require('vitest/suite')`]: 'import of vitest/suite',
  [`require.cache`]: 'require.cache',
};

test('require loads builtins and packages, and resolves paths', (context) =>
  expectPassingSpec(context, {
    'a.spec.ts': specModule(
      `const { join } = require('node:path');
      it('a', () => {
        expect(join('a', 'b')).toBe(['a', 'b'].join(require('node:path').sep));
        expect(require.resolve('vitest/package.json')).toMatch(/package\\.json$/);
        expect(require('vitest').vi).toBe(vi);
      });`,
      ['node:path'],
    ),
  }));

test('require of a JSON file gives one parsed value to each run', async (context) => {
  const { root, client, evidence } = await startFixture(context, {
    'data.json': { baseline: '' },
    'a.spec.ts': specModule(
      `it('a', () => {
        const data = require('./data.json');
        expect(data).toEqual({ items: [1] });
        data.items.push(2);
        expect(require('./data.json')).toBe(data);
      });`,
      ['./data.json'],
    ),
  });
  writeFileSync(join(root, 'data.json'), '\u{feff}{ "items": [1] }');
  const { outcome, process } = await client.baseline(0);
  deepEqual(process, { kind: 'clean' });
  deepEqual(
    outcome.kind === 'completed' && outcome.tests.map((result) => result.outcome),
    ['passed'],
  );
  for (const mutant of [null, 1]) equal((await evidence('a.spec.ts', mutant)).outcome.kind, 'passed');
});

test('a require that could miss a mutant or a dependency marks the file', async (context) => {
  const calls = Object.entries(refusalReasons);
  const { client, evidence, fileNumber } = await startFixture(context, {
    'helper.ts': { source: 'throw new Error("unmutated source")', baseline: '' },
    'other.ts': { source: 'throw new Error("unmutated source")', baseline: '' },
    ...Object.fromEntries(
      calls.map(([call], index) => [
        `${index}.spec.ts`,
        {
          ...specModule(`it('a', () => { try { ${call}; } catch {} });`, ['./helper.ts']),
          unsupportedImports: { './style.css': 'is not a script' },
        },
      ]),
    ),
  });
  for (const [index, [, reason]] of calls.entries()) {
    const spec = `${index}.spec.ts`;
    const expected = { kind: 'unsupported', reason };
    deepEqual((await client.baseline(fileNumber(spec))).outcome, expected);
    deepEqual((await evidence(spec, 1)).outcome, expected);
  }
});

test('an ES module imports what a module assigns to exports and module.exports', (context) =>
  expectPassingSpec(context, {
    'named.ts': { baseline: `exports.foo = 1; exports.bar = exports.foo + 1;` },
    'whole.ts': { baseline: `module.exports = { bar: 2 }; module.exports.late = 3;` },
    'default.ts': { baseline: `exports.default = { bar: 2 };` },
    'primitive.ts': { baseline: `module.exports = 5; exports.lost = 1;` },
    'list.ts': { baseline: `module.exports = [1, 2];` },
    'itself.ts': { baseline: `exports.foo = 1; module.exports = exports;` },
    'inherits.ts': { baseline: `exports.own = exports.hasOwnProperty('missing');` },
    'a.spec.ts': specModule(
      `const load = async (name) => ({ ...(await __vite_ssr_import__('./' + name + '.ts')) });
      it('a', async () => {
        expect(await load('named')).toEqual({ default: { foo: 1, bar: 2 }, foo: 1, bar: 2 });
        expect(await load('whole')).toEqual({ default: { bar: 2, late: 3 }, bar: 2, late: 3 });
        expect(await load('default')).toEqual({ default: { bar: 2 }, bar: 2 });
        expect(await load('primitive')).toStrictEqual({ default: 5, lost: undefined });
        expect(await load('list')).toEqual({ default: [1, 2] });
        expect((await load('itself')).foo).toBe(1);
        expect((await load('itself')).default.foo).toBe(1);
        expect((await load('inherits')).own).toBe(false);
      });`,
      ['named', 'whole', 'default', 'primitive', 'list', 'itself', 'inherits'].map(
        (name) => `./${name}.ts`,
      ),
    ),
  }));

test('a module can declare its own require, module and exports', (context) =>
  expectPassingSpec(context, {
    'a.spec.ts': specModule(
      `const require = (name) => 'my ' + name; const module = 'm'; const exports = 'e';
      it('a', () => { expect([require('x'), module, exports]).toEqual(['my x', 'm', 'e']); });`,
    ),
  }));

test('only the test file sees import.meta.vitest', (context) =>
  expectPassingSpec(context, {
    'a.ts': {
      baseline: `__vite_ssr_exports__.seen = 'vitest' in __vite_ssr_import_meta__;`,
    },
    'a.spec.ts': {
      imports: ['vitest', './a.ts'],
      baseline: `const { expect, it, vi } = __vite_ssr_import_meta__.vitest;
        const api = await __vite_ssr_import__('vitest');
        const { seen } = await __vite_ssr_import__('./a.ts');
        it('a', () => {
          expect(vi).toBe(api.vi);
          expect(it).toBe(api.it);
          expect(seen).toBe(false);
        });`,
    },
  }));
