import { deepEqual } from 'node:assert/strict';
import { mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { resolveProjectSettings } from '../settings/vitest-config.ts';

async function aliasSettings(context: TestContext, config: string) {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-alias-')));
  context.after(() => rmSync(root, { recursive: true }));
  symlinkSync(join(import.meta.dirname, '../node_modules'), join(root, 'node_modules'));
  writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
  writeFileSync(join(root, 'vitest.config.ts'), `export default ${config};`);
  const { projectRefusal, aliases } = await resolveProjectSettings(root);
  return { projectRefusal, aliases };
}

const accepted = (...aliases: readonly { find: string; replacement: string }[]) => ({
  projectRefusal: null,
  aliases,
});

test('a project without an alias has none in its settings', async (context) => {
  deepEqual(await aliasSettings(context, '{}'), accepted());
});

test('the settings hold the aliases of an object in the form that Vite gives them', async (context) => {
  deepEqual(
    await aliasSettings(context, `{ resolve: { alias: { '@': '/src', '~/': '/lib/' } } }`),
    accepted({ find: '@', replacement: '/src' }, { find: '~', replacement: '/lib' }),
  );
});

test('the settings hold the aliases of a list in its order', async (context) => {
  const alias = `[{ find: '@/lib', replacement: '/lib' }, { find: '@', replacement: '/src' }]`;
  deepEqual(
    await aliasSettings(context, `{ resolve: { alias: ${alias} } }`),
    accepted({ find: '@/lib', replacement: '/lib' }, { find: '@', replacement: '/src' }),
  );
});

test('an alias of test.alias comes before one of resolve.alias', async (context) => {
  const config = `{
    resolve: { alias: [{ find: '@', replacement: '/src' }] },
    test: { alias: [{ find: '@', replacement: '/fake' }] },
  }`;
  deepEqual(
    await aliasSettings(context, config),
    accepted({ find: '@', replacement: '/fake' }, { find: '@', replacement: '/src' }),
  );
});

const needsVite = {
  'a RegExp': `[{ find: '@', replacement: '/src' }, { find: /^~/, replacement: '/lib' }]`,
  'a customResolver': `[{ find: '@', replacement: '/src', customResolver: () => null }]`,
};

for (const [reason, alias] of Object.entries(needsVite)) {
  test(`an alias with ${reason} sends the project to stock vitest`, async (context) => {
    const refusalOf = async (config: string) =>
      (await aliasSettings(context, config)).projectRefusal;
    deepEqual(
      await refusalOf(`{ resolve: { alias: ${alias} } }`),
      'project setting: resolve.alias',
    );
    deepEqual(await refusalOf(`{ test: { alias: ${alias} } }`), 'project setting: test.alias');
  });
}
