import { deepEqual, equal } from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { resolveProjectSettings } from '../settings/vitest-config.ts';
import { specModule, startFixture } from './fixture-project.ts';

test('an unsupported API marks the file, also when the spec catches the error', async (context) => {
  const inSpec = (call: string) =>
    specModule(`const vitest = await __vite_ssr_import__('vitest');
      it('a', () => {});
      try { ${call} } catch {}`);
  const files = {
    'vi.mock': inSpec(`vi.mock('./a.ts')`),
    'vi.hoisted': inSpec('vi.hoisted(() => 1)'),
    'vi.importActual': inSpec(`vi.importActual('./a.ts')`),
    'test.extend': inSpec('it.extend({})'),
    'expect.addEqualityTesters': inSpec('expect.addEqualityTesters([])'),
    'vitest export aroundEach': inSpec('vitest.aroundEach(() => {})'),
    'vitest export inject': inSpec(`vitest.inject('port')`),
    'test option retry': specModule(`it('a', { retry: 2 }, () => {});`),
    'describe.shuffle': specModule(`describe.shuffle('a', () => { it('b', () => {}); });`),
    'import of vitest/suite': inSpec(`await __vite_ssr_import__('vitest/suite')`),
    'import of the computed specifier "./other.ts"': inSpec(
      `await __vite_ssr_dynamic_import__('./other.ts')`,
    ),
    'a test function that does not come from the vitest import': specModule(
      `describe('a', (test) => { test('b', () => {}); });`,
    ),
    'import of "./style.css": is not a script': {
      ...inSpec(`await __vite_ssr_import__('./style.css')`),
      unsupportedImports: { './style.css': 'is not a script' },
    },
    'vi.doMock': specModule(`it('a', () => { try { vi.doMock('./a.ts'); } catch {} });`),
    'test environment jsdom': {
      ...inSpec(''),
      source: '/** @vitest-environment jsdom */\nit("a", () => {});',
    },
  };
  const { client, evidence, fileNumber } = await startFixture(
    context,
    Object.fromEntries(
      Object.entries(files).map(([, module], index) => [`${index}.spec.ts`, module]),
    ),
  );

  for (const [index, reason] of Object.keys(files).entries()) {
    const spec = `${index}.spec.ts`;
    const expected = { kind: 'unsupported', reason };
    deepEqual((await client.baseline(fileNumber(spec))).outcome, expected);
    deepEqual((await evidence(spec, 1)).outcome, expected);
  }
});

function projectWithConfig(context: TestContext, config: string): string {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-settings-')));
  symlinkSync(join(import.meta.dirname, '../node_modules'), join(root, 'node_modules'));
  context.after(() => rmSync(root, { recursive: true }));
  writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
  writeFileSync(join(root, 'vitest.config.ts'), `export default { test: ${config} };`);
  return root;
}

test('the test files follow the include and exclude lists of the vitest config', async (context) => {
  const root = projectWithConfig(
    context,
    `{ include: ['src/**/*.check.?(c|m)ts'], exclude: ['./src/slow/**/*'] }`,
  );
  const found = ['src/.hidden/b.check.mts', 'src/a.check.ts'];
  const ignored = [
    'a.check.ts',
    'src/a.spec.ts',
    'src/node_modules/c.check.ts',
    'src/slow/d.check.ts',
  ];
  for (const path of [...found, ...ignored]) {
    mkdirSync(dirname(join(root, path)), { recursive: true });
    writeFileSync(join(root, path), '');
  }
  const { testFiles } = await resolveProjectSettings(root);
  deepEqual(
    testFiles.map((path) => relative(root, path)),
    found,
  );
});

test('a project setting that the harness cannot honour marks each file', async (context) => {
  const root = projectWithConfig(
    context,
    `{ setupFiles: ['./missing-setup.ts'], retry: 2, testTimeout: 123 }`,
  );

  const { unsupported, testTimeout, environment } = await resolveProjectSettings(root);
  deepEqual(
    { unsupported, testTimeout, environment },
    {
      unsupported: ['project setting: setupFiles', 'project setting: retry'],
      testTimeout: 123,
      environment: 'node',
    },
  );

  const { client } = await startFixture(
    context,
    { 'a.spec.ts': specModule(`it('a', () => {});`) },
    { unsupported },
  );
  deepEqual((await client.baseline(0)).outcome, {
    kind: 'unsupported',
    reason: 'project setting: setupFiles',
  });
});

test('the settings name what sends the project or one file to stock vitest', async (context) => {
  const root = projectWithConfig(context, '{}');
  const refusalWith = async (config: string) => {
    writeFileSync(join(root, 'vitest.config.ts'), `export default ${config};`);
    const { projectRefusal, unsupported } = await resolveProjectSettings(root);
    return { projectRefusal, unsupported };
  };
  const onlyInAuto = (setting: string) => ({
    projectRefusal: `project setting: ${setting}`,
    unsupported: [],
  });
  const nested = `{ plugins: [false, [Promise.resolve({ name: 'mine' })]] }`;
  deepEqual(await refusalWith(nested), onlyInAuto('plugin mine'));
  const alias = `{ resolve: { alias: { '@': '/src' } } }`;
  const accepted = { projectRefusal: null, unsupported: [] };
  deepEqual(await refusalWith(alias), accepted);
  deepEqual(await refusalWith(`{ test: { alias: { a: '/a' } } }`), accepted);
  const pattern = `{ resolve: { alias: [{ find: /^@/, replacement: '/src' }] } }`;
  deepEqual(await refusalWith(pattern), onlyInAuto('resolve.alias'));
  deepEqual(await refusalWith(`{ test: { retry: 1 } }`), {
    projectRefusal: 'project setting: retry',
    unsupported: ['project setting: retry'],
  });
  deepEqual(await refusalWith(`{ test: { globals: true } }`), {
    projectRefusal: null,
    unsupported: [],
  });

  writeFileSync(join(root, 'page.test.ts'), '// @vitest-environment jsdom');
  writeFileSync(join(root, 'plain.test.ts'), '');
  writeFileSync(
    join(root, 'vitest.config.ts'),
    `export default { resolve: { tsconfigPaths: true }, test: { testTimeout: 9 } };`,
  );
  const { projectRefusal, fileRefusals } = await resolveProjectSettings(root);
  equal(projectRefusal, null);
  deepEqual(fileRefusals, { [join(root, 'page.test.ts')]: 'test environment jsdom' });
});

test('vitest 5 without the files that the fast loop loads goes to stock vitest', async (context) => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-vitest5-')));
  context.after(() => rmSync(root, { recursive: true }));
  const installed = realpathSync(join(import.meta.dirname, '../node_modules/vitest'));
  const dist = join(root, 'node_modules/vitest/dist');
  mkdirSync(dist, { recursive: true });
  writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
  writeFileSync(join(dist, '../package.json'), '{ "type": "module", "version": "5.0.0" }');
  symlinkSync(join(installed, '../tinyglobby'), join(root, 'node_modules/tinyglobby'));
  writeFileSync(
    join(dist, 'node.js'),
    `export * from ${JSON.stringify(join(installed, 'dist/node.js'))};
    export const version = '5.0.0';`,
  );
  const refusalWith = async (files: readonly string[]) => {
    for (const file of files) writeFileSync(join(dist, file), '');
    const { projectRefusal, unsupported } = await resolveProjectSettings(root);
    for (const file of files) rmSync(join(dist, file));
    return { projectRefusal, unsupported };
  };
  const refused = {
    projectRefusal: 'project setting: vitest 5 internal layout',
    unsupported: ['project setting: vitest 5 internal layout'],
  };

  deepEqual(await refusalWith(['browser.js', 'runtime.js']), {
    projectRefusal: null,
    unsupported: [],
  });
  deepEqual(await refusalWith(['runtime.js']), refused);
  deepEqual(await refusalWith(['browser.js']), refused);
});

test('a snapshot that does not match fails, and no snapshot file is written', async (context) => {
  const { client, root } = await startFixture(context, {
    'inline.spec.ts': specModule(`
      it('matches', () => { expect({ a: 1 }).toMatchInlineSnapshot(\`
        {
          "a": 1,
        }
      \`); });
      it('differs', () => { expect(2).toMatchInlineSnapshot('1'); });
      it('is missing', () => { expect(2).toMatchInlineSnapshot(); });
      it('has no file', () => { expect(2).toMatchSnapshot(); });`),
  });
  const { outcome } = await client.baseline(0);
  deepEqual(
    outcome.kind === 'completed' && outcome.tests.map((result) => result.outcome),
    ['passed', 'failed', 'failed', 'failed'],
  );
  deepEqual(existsSync(join(root, '__snapshots__')), false);
});

test('globals: true exposes vitest APIs on globalThis in the fast loop', async (context) => {
  const { client } = await startFixture(
    context,
    {
      'globals.spec.ts': {
        baseline: `describe('math', () => { it('adds', () => { expect(1 + 2).toBe(3); }); });`,
      },
    },
    { globals: true },
  );
  const reply = await client.baseline(0);
  deepEqual(reply.process, { kind: 'clean' });
  deepEqual(
    reply.outcome.kind === 'completed' && reply.outcome.tests.map((result) => result.outcome),
    ['passed'],
  );
});

test('__dirname and __filename are available and shadowable in the fast loop', async (context) => {
  const { client } = await startFixture(context, {
    'read.spec.ts': specModule(
      `it('reads __dirname and __filename', () => {
        expect(__dirname).toBe(__vite_ssr_import_meta__.dirname);
        expect(__filename).toBe(__vite_ssr_import_meta__.filename);
      });`,
    ),
    'shadow.spec.ts': specModule(
      `const __dirname = '/custom';
      it('allows shadowing', () => { expect(__dirname).toBe('/custom'); });`,
    ),
  });
  for (const file of [0, 1]) {
    const reply = await client.baseline(file);
    deepEqual(reply.process, { kind: 'clean' });
    deepEqual(
      reply.outcome.kind === 'completed' && reply.outcome.tests.map((result) => result.outcome),
      ['passed'],
    );
  }
});

test('the settings resolver ends when the config of the project leaves a timer open', (context) => {
  const root = projectWithConfig(context, '{ testTimeout: 321 }');
  const config = join(root, 'vitest.config.ts');
  writeFileSync(config, `setInterval(() => {}, 1000);\n${readFileSync(config, 'utf8')}`);
  const output = join(root, 'settings.json');

  const resolver = join(import.meta.dirname, '../settings/resolve.ts');
  const { status, signal } = spawnSync(process.execPath, [resolver, root, output], {
    cwd: root,
    timeout: 30_000,
  });

  deepEqual({ status, signal }, { status: 0, signal: null });
  deepEqual(JSON.parse(readFileSync(output, 'utf8')).testTimeout, 321);
});
