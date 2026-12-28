import { deepEqual, equal, throws } from 'node:assert/strict';
import {
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { resolveProjectSettings } from '../settings/vitest-config.ts';
import { MissingVitestError, vitestDirectory } from '../vitest/location.ts';
import { startFixture } from './fixture-project.ts';

function tempRoot(context: TestContext, prefix: string): string {
  const root = realpathSync(mkdtempSync(join(tmpdir(), prefix)));
  context.after(() => rmSync(root, { recursive: true }));
  return root;
}

function projectWithPlugins(context: TestContext, names: readonly string[]): string {
  const root = tempRoot(context, 'tsmutant-vite-plus-config-');
  symlinkSync(join(import.meta.dirname, '../node_modules'), join(root, 'node_modules'));
  writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
  const plugins = names.map((name) => `{ name: ${JSON.stringify(name)} }`).join(', ');
  writeFileSync(join(root, 'vitest.config.ts'), `export default { plugins: [${plugins}] };`);
  return root;
}

test('vitestDirectory falls back through symlinked pnpm vite-plus layout', (context) => {
  const root = tempRoot(context, 'tsmutant-vite-plus-pnpm-');
  writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
  const vitePlusDir = join(root, 'node_modules/.pnpm/vite-plus@1.0.0/node_modules/vite-plus');
  const vitestDir = join(root, 'node_modules/.pnpm/vitest@4.1.0/node_modules/vitest');
  mkdirSync(vitePlusDir, { recursive: true });
  mkdirSync(vitestDir, { recursive: true });
  writeFileSync(join(vitePlusDir, 'package.json'), '{ "name": "vite-plus", "version": "1.0.0" }');
  writeFileSync(join(vitestDir, 'package.json'), '{ "name": "vitest", "version": "4.1.0" }');
  symlinkSync(
    '../../vitest@4.1.0/node_modules/vitest',
    join(root, 'node_modules/.pnpm/vite-plus@1.0.0/node_modules/vitest'),
  );
  symlinkSync(
    '.pnpm/vite-plus@1.0.0/node_modules/vite-plus',
    join(root, 'node_modules/vite-plus'),
  );
  equal(vitestDirectory(root), vitestDir);
});

test('MissingVitestError mentions vite-plus when node_modules exists without vitest', (context) => {
  const root = tempRoot(context, 'tsmutant-vite-plus-missing-');
  writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
  mkdirSync(join(root, 'node_modules'));
  throws(
    () => vitestDirectory(root),
    (error) => error instanceof MissingVitestError && /vitest 4 or 5 \(or vite-plus\)/.test(error.message),
  );
});

test('resolveProjectSettings accepts the four built-in vite-plus plugins and rejects others', async (context) => {
  const allowed = await resolveProjectSettings(
    projectWithPlugins(context, [
      'vite-plus:vitest-resolver',
      'vite-plus:auto-inline-matcher-deps',
      'vite-plus:coverage-version-guard',
      'vite-plus:vitest-cache-paths',
    ]),
  );
  equal(allowed.projectRefusal, null);

  const rejected = await resolveProjectSettings(projectWithPlugins(context, ['vite-plus:other']));
  equal(rejected.projectRefusal, 'project setting: plugin vite-plus:other');
});

test('fast loop runs specs importing from vite-plus/test and refuses subpaths', async (context) => {
  const { client, evidence, fileNumber } = await startFixture(context, {
    'a.spec.ts': {
      imports: ['vite-plus/test'],
      baseline: `const { describe, expect, it, vi } = await __vite_ssr_import__('vite-plus/test');
        describe('vite-plus/test', () => {
          it('provides vitest runtime and require interop', () => {
            const spy = vi.fn(() => 42);
            expect(spy()).toBe(42);
            expect(require('vite-plus/test').vi).toBe(vi);
          });
        });`,
    },
    'subpath.spec.ts': {
      imports: ['vite-plus/test/node'],
      baseline: `await __vite_ssr_import__('vite-plus/test/node');`,
    },
  });

  const baseline = await client.baseline(fileNumber('a.spec.ts'));
  deepEqual(baseline.process, { kind: 'clean' });
  deepEqual(
    baseline.outcome.kind === 'completed' && baseline.outcome.tests.map(({ outcome }) => outcome),
    ['passed'],
  );
  equal((await evidence('a.spec.ts', null)).outcome.kind, 'passed');

  const expected = { kind: 'unsupported', reason: 'import of vite-plus/test/node' };
  deepEqual((await client.baseline(fileNumber('subpath.spec.ts'))).outcome, expected);
  deepEqual((await evidence('subpath.spec.ts', 1)).outcome, expected);
});
