import { deepEqual, equal, ok, rejects } from 'node:assert/strict';
import { test } from 'node:test';

import { openVitest } from '../stock/instance.ts';
import { StockProject } from './stock-lane-project.ts';

const config = `
  import { defineConfig } from 'vitest/config';
  export default defineConfig({
    resolve: { alias: { '@': new URL('./src', import.meta.url).pathname } },
    test: { setupFiles: ['./tests/setup.ts'] },
  });
`;

test('the imports of a test file follow the pipeline of the project', (context) => {
  const project = new StockProject(context, {
    'vitest.config.ts': config,
    'tests/setup.ts': `import '@/for-setup';`,
    'src/for-setup.ts': `export {};`,
    'src/direct.ts': `export { below } from './below';`,
    'src/below.ts': `export const below = 1;`,
    'src/later.ts': `export const later = 1;`,
    'src/actual.ts': `export const actual = 1;`,
    'src/automocked.ts': `export const automocked = 1;`,
    'src/__mocks__/automocked.ts': `export { automocked } from '../for-mock';`,
    'src/for-mock.ts': `export const automocked = 2;`,
    'src/unused.ts': `export const unused = 1;`,
    'src/only-type.ts': `export interface OnlyType { readonly a: 1 }`,
    'node_modules/dependency/package.json': `{ "main": "index.test.js" }`,
    'node_modules/dependency/index.test.js': ``,
    'tests/all.test.ts': `
      import { it, vi } from 'vitest';
      import { below } from '@/direct';
      import type { OnlyType } from '@/only-type';
      vi.mock('@/automocked');
      it('imports', async () => {
        const type: OnlyType = { a: 1 };
        await import('@/later');
        await vi.importActual('@/actual');
        return void [below, type];
      });`,
  });
  deepEqual(project.importedBy('tests/all.test.ts'), [
    'src/__mocks__/automocked.ts',
    'src/actual.ts',
    'src/automocked.ts',
    'src/below.ts',
    'src/direct.ts',
    'src/for-mock.ts',
    'src/for-setup.ts',
    'src/later.ts',
    'tests/all.test.ts',
    'tests/setup.ts',
  ]);
});

test('a computed import can load each module', (context) => {
  const project = new StockProject(context, {
    'src/a.ts': `export const a = 1;`,
    'tests/computed.test.ts': `
      import { it } from 'vitest';
      const load = (name: string) => import(/* @vite-ignore */ name);
      it('loads', async () => { await load('../src/a.ts'); });`,
  });
  equal(project.importedBy('tests/computed.test.ts'), 'unknown');
});

test('a package that is a link to the project is a part of the project', (context) => {
  const project = new StockProject(context, {
    'package.json': `{ "name": "own", "type": "module", "exports": "./src/index.ts" }`,
    'vitest.config.ts': `export default { test: { deps: { optimizer: { ssr: {
      enabled: true, include: ['own'] } } } } };`,
    'src/index.ts': `export const own = 1;`,
    'tests/own.test.ts': `
      import { expect, it } from 'vitest';
      import { own } from 'own';
      it('is own', () => { expect(own).toBe(1); });`,
  });
  const imported = project.importedBy('tests/own.test.ts');
  ok(imported?.includes('src/index.ts'), String(imported));
});

test('the test files of all projects count, without the tests of packages', (context) => {
  const spec = `import { it } from 'vitest'; it('runs', () => {});`;
  const project = new StockProject(context, {
    'vitest.config.ts': `export default { test: { projects: [
      { test: { name: 'one', include: ['one/**/*.test.ts'], exclude: [] } },
      { test: { name: 'two', include: ['**/*.check.ts'], exclude: [] } },
    ] } };`,
    'one/a.test.ts': spec,
    'two/b.check.ts': spec,
    'two/c.test.ts': spec,
    'node_modules/dependency/d.check.ts': spec,
  });
  deepEqual([...project.resolveSettings().keys()], ['one/a.test.ts', 'two/b.check.ts']);
  deepEqual([...project.resolveSettings(['two/b.check.ts']).keys()], ['two/b.check.ts']);
});

test('a benchmark is not a test file', (context) => {
  const project = new StockProject(context, {
    'vitest.config.ts': `export default { test: { benchmark: { enabled: true } } };`,
    'tests/a.bench.ts': `import { it } from 'vitest'; it('is a benchmark', () => {});`,
    'tests/a.test.ts': `import { it } from 'vitest'; it('runs', () => {});`,
  });
  deepEqual([...project.resolveSettings().keys()], ['tests/a.test.ts']);
});

test('a test project that cannot start gives its own error', async (context) => {
  const { root } = new StockProject(context, {
    'vitest.config.ts': `
      const broken = { name: 'broken', config: () => { throw new Error('no license key'); } };
      export default { test: { projects: [{ plugins: [broken], test: { name: 'paid' } }] } };`,
  });
  await rejects(openVitest(root, []), /no license key/);
});
