import { deepEqual } from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { resolveProjectSettings } from '../settings/vitest-config.ts';
import { specModule, startFixture } from './fixture-project.ts';

function projectWithConfig(context: TestContext, config: string): string {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-defines-')));
  context.after(() => rmSync(root, { recursive: true }));
  symlinkSync(join(import.meta.dirname, '../node_modules'), join(root, 'node_modules'));
  writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
  writeFileSync(join(root, 'vitest.config.ts'), `export default ${config};`);
  return root;
}

function restoreEnvironmentAfter(context: TestContext): void {
  const before = { ...process.env };
  context.after(() => {
    for (const name of Object.keys(process.env)) if (!(name in before)) delete process.env[name];
    Object.assign(process.env, before);
  });
}

const define = `{
  __DEV__: 'true',
  __STR__: '"hello"',
  __NUM__: 7,
  __OBJ__: { a: 1 },
  'MY_OBJ.VAL': '42',
  __EXPR__: '1 + 2',
  'process.env.FOO': '"bar"',
  'process.env.COUNT': 5,
  'process.env.JSON': '{"a":1}',
  'process.env.EXPR': '"a" + "b"',
  'process.env.SHARED': '"from define"',
  'process.env.VITEST': '"from define"',
  'process.env.NODE_ENV': '"production"',
  'import.meta.env.VITE_NAME': '"named"',
  'import.meta.env.VITE_EXPR': '1 + 2',
}`;

const observations = `{
  dev: __DEV__,
  str: __STR__,
  num: __NUM__,
  obj: __OBJ__,
  dotted: MY_OBJ.VAL,
  owner: globalThis.MY_OBJ,
  expression: __EXPR__,
  expressionGlobal: globalThis.__EXPR__,
  foo: process.env.FOO,
  count: process.env.COUNT,
  json: process.env.JSON,
  environmentExpression: process.env.EXPR,
  shared: process.env.SHARED,
  vitest: process.env.VITEST,
  nodeEnv: process.env.NODE_ENV,
  viteName: process.env.VITE_NAME,
  viteExpression: String(process.env.VITE_EXPR),
}`;

test('defines have the same values in the fast loop as in stock vitest', async (context) => {
  restoreEnvironmentAfter(context);
  const root = projectWithConfig(
    context,
    `{ define: ${define}, test: { env: { SHARED: 'from test.env' } } }`,
  );
  const observed = join(root, 'observed.json');
  const observe = `it('observes', () => {
    process.getBuiltinModule('node:fs').writeFileSync(${JSON.stringify(observed)}, JSON.stringify(${observations}));
  });`;
  writeFileSync(join(root, 'a.test.ts'), `import { it } from 'vitest';\n${observe}`);
  const vitest = join(root, 'node_modules/vitest/vitest.mjs');
  const { status, stderr } = spawnSync(process.execPath, [vitest, 'run'], {
    cwd: root,
    encoding: 'utf8',
  });
  deepEqual({ status, stderr }, { status: 0, stderr: '' });
  const inStock = JSON.parse(readFileSync(observed, 'utf8'));
  deepEqual(
    [inStock.dev, inStock.str, inStock.dotted, inStock.expression, inStock.foo, inStock.shared],
    [true, 'hello', 42, 3, 'bar', 'from test.env'],
  );
  rmSync(observed);

  const settings = await resolveProjectSettings(root);
  deepEqual([settings.projectRefusal, settings.unsupported], [null, []]);
  const { client } = await startFixture(context, { 'a.spec.ts': specModule(observe) }, settings);
  const reply = await client.baseline(0);

  deepEqual(reply.process, { kind: 'clean' });
  deepEqual(
    reply.outcome.kind === 'completed' && reply.outcome.tests.map(({ outcome }) => outcome),
    ['passed'],
  );
  deepEqual(JSON.parse(readFileSync(observed, 'utf8')), inStock);
});

test('only defines that vite replaces reach the build', async (context) => {
  restoreEnvironmentAfter(context);
  const { replaceDefines } = await resolveProjectSettings(
    projectWithConfig(context, `{ define: ${define} }`),
  );
  deepEqual(Object.fromEntries(replaceDefines), {
    'MY_OBJ.VAL': '42',
    __EXPR__: '1 + 2',
    'process.env.EXPR': '"a" + "b"',
  });
});

test('a define that JSON cannot carry sends the project to stock vitest', async (context) => {
  const refused = {
    defines: ['undefined', 'NaN', 'Infinity', '1n', '() => 1', 'Symbol()', '{ a: undefined }'],
    define: ['1n', '() => 1', 'Symbol()'],
  };
  for (const [setting, values] of Object.entries(refused)) {
    const key = setting === 'defines' ? '__VALUE__' : 'MY_OBJ.VAL';
    for (const value of values) {
      const root = projectWithConfig(context, `{ define: { '${key}': ${value} } }`);
      const settings = await resolveProjectSettings(root);
      deepEqual(settings.projectRefusal, `project setting: ${setting}`, value);
      JSON.stringify(settings);
    }
  }
});

test('a define that a test changes has its own value again in the next file', async (context) => {
  const { client } = await startFixture(
    context,
    {
      'changes.spec.ts': specModule(`it('changes', () => {
        __DEV__ = false;
        __OBJ__.nested.a = 2;
        MY_OBJ.VAL = 3;
      });`),
      'reads.spec.ts': specModule(`it('reads', () => {
        expect([__DEV__, __OBJ__, MY_OBJ]).toEqual([true, { nested: { a: 1 } }, { VAL: 42 }]);
      });`),
    },
    {
      defines: { __DEV__: true, __OBJ__: { nested: { a: 1 } } },
      replaceDefines: [['MY_OBJ.VAL', '42']],
    },
  );
  deepEqual((await client.baseline(0)).process, {
    kind: 'dirty',
    reasons: [
      'globalThis[__DEV__] changed',
      'MY_OBJ[VAL] changed',
      '__OBJ__.nested[a] changed',
    ],
  });
  const { outcome } = await client.baseline(1);
  deepEqual(outcome.kind === 'completed' && outcome.tests.map((result) => result.outcome), [
    'passed',
  ]);
});
