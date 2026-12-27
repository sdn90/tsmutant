import { deepEqual, equal, match, ok } from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import {
  cpSync,
  globSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, describe, test } from 'node:test';

import { MalformedInput } from '../parse.ts';
import { directoryState } from '../dev/directory-state.ts';
import { runStockPath } from '../dev/stock-path-run.ts';
import { installedVitest } from '../stock/installed-vitest.ts';
import { InstrumentedSource } from '../stock/plugin/instrumented-source.ts';

const binary = process.env['TSMUTANT_BINARY'];
const skip = binary === undefined && 'TSMUTANT_BINARY is not set';
const { majorVersion } = installedVitest(import.meta.dirname);
const skipNested = majorVersion < 5 && 'vitest 4 ignores test.projects in the config file of a project';
const instrumentedBuilds = ['baseline', 'mutant'] as const;

interface RecordedMutant {
  readonly id: number;
  readonly module: string;
  readonly mutator: string;
  readonly replacement: string;
}

class Shop {
  readonly directory = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-shop-')));
  readonly root = join(this.directory, 'shop');
  readonly instrumentedSource = join(this.directory, 'instrumented');
  #runs = 0;

  constructor(files: Readonly<Record<string, string>> = {}) {
    cpSync(join(import.meta.dirname, 'stock-plugin/fixture'), this.root, { recursive: true });
    const installed = join(import.meta.dirname, '../node_modules');
    mkdirSync(join(this.root, 'node_modules'));
    for (const name of readdirSync(installed).filter((entry) => entry !== '.vite')) {
      symlinkSync(join(installed, name), join(this.root, 'node_modules', name));
    }
    for (const [name, text] of Object.entries(files)) this.write(name, text);
    execFileSync(binary!, ['instrument', this.root, `--out=${this.instrumentedSource}`]);
  }

  write(name: string, text: string): void {
    mkdirSync(dirname(join(this.root, name)), { recursive: true });
    writeFileSync(join(this.root, name), text);
  }

  mutant(module: string, replacement: string): number {
    const manifest = readFileSync(join(this.instrumentedSource, 'manifest.json'), 'utf8');
    const { mutants } = JSON.parse(manifest) as { readonly mutants: readonly RecordedMutant[] };
    const found = mutants.filter(
      (mutant) => mutant.module === join(this.root, module) && mutant.replacement === replacement,
    );
    equal(found.length, 1, `${module} has one mutant ${replacement}`);
    return found[0]!.id;
  }

  run({
    settings,
    ...options
  }: Partial<Parameters<typeof runStockPath>[0]> & { readonly settings?: string } = {}): ReturnType<
    typeof runStockPath
  > {
    this.#runs += 1;
    const run = join(this.directory, `run-${this.#runs}`);
    const config = `variant-${this.#runs}.config.ts`;
    if (settings !== undefined) {
      this.write(
        config,
        `import { mergeConfig } from 'vitest/config';
         import base from './vitest.config.ts';
         export default mergeConfig(base, ${settings});`,
      );
    }
    return runStockPath({
      root: this.root,
      build: 'mutant',
      instrumentedSource: this.instrumentedSource,
      cacheDirectory: `${run}-cache`,
      output: `${run}.json`,
      ...(settings !== undefined && { config }),
      ...options,
    });
  }

  remove(): void {
    rmSync(this.directory, { recursive: true });
  }
}

const failedFiles = ({ results }: Awaited<ReturnType<Shop['run']>>): string[] =>
  [...results]
    .filter(([, tests]) => tests.size === 0 || [...tests.values()].includes('failed'))
    .map(([file]) => file)
    .sort();

describe('the stock path plugin', { skip, concurrency: 4 }, () => {
  const shop = skip === false ? new Shop() : undefined!;
  after(() => shop?.remove());

  for (const build of instrumentedBuilds) {
    test(`the ${build} build gives the results of stock vitest`, async () => {
      const stock = await shop.run({ build: 'none' });
      equal(stock.results.size, 8);
      deepEqual(failedFiles(stock), []);
      const instrumented = await shop.run({ build });
      equal(instrumented.error, null);
      deepEqual(instrumented.results, stock.results);
    });
  }

  for (const pool of ['threads', 'vmThreads', 'vmForks']) {
    test(`the switch exists before the project modules in the pool ${pool}`, async () => {
      const outcome = await shop.run({ pool });
      equal(outcome.error, null);
      deepEqual(failedFiles(outcome), []);
    });
  }

  test('the switch is ready before the next setup file starts', async () => {
    const outcome = await shop.run({
      settings: `{
        test: { sequence: { setupFiles: 'parallel' } },
        plugins: [{
          name: 'slow-switch',
          transform: async (code, id) => {
            if (id.endsWith('/stock/plugin/switch.ts')) {
              await new Promise((resolve) => setTimeout(resolve, 500));
            }
          },
        }],
      }`,
      testFiles: ['tests/checkout.test.ts'],
    });
    equal(outcome.error, null);
    deepEqual(failedFiles(outcome), []);
  });

  test('a test that mocks a module does not detect its mutants', async () => {
    const outcome = await shop.run({ mutant: shop.mutant('src/lib/price.ts', 'amount / 2') });
    deepEqual(failedFiles(outcome), [
      'tests/actual.test.ts',
      'tests/checkout.test.ts',
      'tests/query.test.ts',
    ]);
  });

  test('the raw text of a mutated module is the text on disk', async () => {
    const mutant = shop.mutant('src/lib/price.ts', 'amount / 2');
    const { results } = await shop.run({ mutant, testFiles: ['tests/query.test.ts'] });
    deepEqual(Object.fromEntries(results.get('tests/query.test.ts')!), {
      'a module with another query runs its code': 'failed',
      'the raw text is the text on disk': 'passed',
    });
  });

  test('a mutant in an aliased module is detected', async () => {
    const outcome = await shop.run({ mutant: shop.mutant('src/checkout.ts', 'sum -= tax(price(amount))') });
    deepEqual(failedFiles(outcome), ['tests/checkout.test.ts', 'tests/mocked.test.ts']);
  });

  test('a mutant in a component is detected', async () => {
    const outcome = await shop.run({ mutant: shop.mutant('src/Badge.tsx', 'loud || <b>!</b>') });
    deepEqual(failedFiles(outcome), ['tests/badge.test.tsx']);
  });

  test('a failure names the place in the source on disk', async () => {
    const settings = `{ test: { include: ['positions/*.test.ts'] } }`;
    const place = (file: string, start: string): string => {
      const lines = readFileSync(join(shop.root, file), 'utf8').split('\n');
      const line = lines.findIndex((text) => text.includes(start));
      return `${file}:${line + 1}:${lines[line]!.indexOf(start) + 1}`;
    };
    const expected = [
      place('src/positions.ts', `toBe('expected')`),
      place('src/positions.ts', 'name;'),
      place('positions/positions.test.ts', 'toBe(3)'),
    ];
    for (const build of ['none', ...instrumentedBuilds] as const) {
      const { failures } = await shop.run({
        build,
        settings,
        testFiles: ['positions/positions.test.ts'],
      });
      deepEqual(
        failures.map((failure) => /\(?([^\s(]+:\d+:\d+)\)?$/m.exec(failure)![1]!.replace(`${shop.root}/`, '')),
        expected,
        build,
      );
    }
  });

  test('a transform of a project plugin applies to the instrumented text', async () => {
    const settings = `{
      plugins: [{
        name: 'higher-tax',
        enforce: 'pre',
        transform: (code, id) =>
          id.endsWith('/src/lib/tax.ts') ? code.replace('amount + __RATE__', 'amount + __RATE__ * 10') : undefined,
      }],
    }`;
    const stock = await shop.run({ build: 'none', settings });
    deepEqual(failedFiles(stock), ['tests/checkout.test.ts', 'tests/mocked.test.ts']);
    const instrumented = await shop.run({ settings });
    equal(instrumented.error, null);
    deepEqual(instrumented.results, stock.results);
  });

  test('a module text that a project plugin supplies stops the run', async () => {
    const { failures } = await shop.run({
      settings: `{
        plugins: [{
          name: 'own-tax',
          enforce: 'pre',
          load: (id) =>
            id.endsWith('/src/lib/tax.ts') ? 'export const tax = (amount) => amount + 3;' : undefined,
        }],
      }`,
      testFiles: ['tests/checkout.test.ts'],
    });
    match(failures.join('\n'), /src\/lib\/tax\.ts: the text in Vite is not the text that tsmutant instrumented/);
  });

  test('a build does not reuse the transformed modules of the other build', async () => {
    const settings = `{ test: { experimental: { fsModuleCache: true } } }`;
    const cacheDirectory = join(shop.directory, 'shared-cache');
    const mutant = shop.mutant('src/lib/price.ts', 'amount / 2');
    const run = (options: Parameters<Shop['run']>[0]): ReturnType<Shop['run']> =>
      shop.run({ settings, cacheDirectory, testFiles: ['tests/checkout.test.ts'], ...options });
    await run({ build: 'baseline' });
    ok(globSync('transformed/*', { cwd: cacheDirectory }).length > 5);
    for (const build of ['mutant', 'mutant', 'baseline'] as const) {
      const outcome = await run({ build, ...(build === 'mutant' && { mutant }) });
      equal(outcome.error, null);
      deepEqual(failedFiles(outcome), build === 'mutant' ? ['tests/checkout.test.ts'] : []);
    }
  });

  describe('the completeness check', () => {
    const optimized = `deps: { optimizer: { client: { enabled: true, include: ['@/checkout'] } } }`;

    test('passes when the project asks to optimize its own module', async () => {
      const mutant = shop.mutant('src/checkout.ts', 'sum -= tax(price(amount))');
      const outcome = await shop.run({ settings: `{ test: { ${optimized} } }`, mutant });
      equal(outcome.error, null);
      deepEqual(failedFiles(outcome), ['tests/checkout.test.ts', 'tests/mocked.test.ts']);
    });

    test('names the modules in a bundle that the optimizer made', async () => {
      const { error } = await shop.run({
        settings: `{
          plugins: [{
            name: 'optimizer-setting-that-stays',
            enforce: 'pre',
            configResolved: ({ environments }) => {
              Object.defineProperty(environments.client.optimizeDeps, 'include', {
                get: () => ['@/checkout'],
                set() {},
              });
            },
          }],
          test: { ${optimized} },
        }`,
        testFiles: ['tests/checkout.test.ts'],
      });
      equal(error?.name, 'UninstrumentedModules');
      deepEqual(
        error.message.split('\n').slice(1),
        ['src/checkout.ts', 'src/lib/price.ts', 'src/lib/tax.ts'].map((path) => join(shop.root, path)),
      );
    });

    test('stops when no test project has the plugin', async () => {
      const { error } = await shop.run({
        settings: `{
          plugins: [{
            name: 'projects-of-its-own',
            enforce: 'pre',
            configResolved: {
              order: 'pre',
              handler: ({ test }) => {
                const own = [{ extends: './vitest.config.ts', test: { name: 'own' } }];
                Object.defineProperty(test, 'projects', { enumerable: true, get: () => own, set() {} });
              },
            },
          }],
        }`,
      });
      equal(error?.name, 'NoInstrumentedProject');
    });

    test('names a module that Node loads without Vite', async () => {
      const { error } = await shop.run({
        settings: `{ test: { server: { deps: { external: [/src\\/lib\\/tax/] } } } }`,
      });
      equal(error?.name, 'UninstrumentedModules');
      deepEqual(error.message.split('\n').slice(1), [join(shop.root, 'src/lib/tax.ts')]);
    });

    test('names a module that lost its instrumented text in a later plugin', async () => {
      const { error } = await shop.run({
        settings: `{
          plugins: [{
            name: 'replaced-tax',
            transform: (code, id) =>
              id.endsWith('/src/lib/tax.ts') ? 'export const tax = (amount) => amount + 3;' : undefined,
          }],
        }`,
      });
      equal(error?.name, 'UninstrumentedModules');
      deepEqual(error.message.split('\n').slice(1), [join(shop.root, 'src/lib/tax.ts')]);
    });
  });

  for (const [setting, name] of [
    [
      `browser: {
        enabled: true,
        provider: {
          name: 'none',
          serverFactory: () => ({
            plugins: [],
            config: () => ({}),
          }),
        },
        instances: [{ browser: 'chromium' }],
      }`,
      'the browser mode',
    ],
    ['experimental: { viteModuleRunner: false }', 'experimental.viteModuleRunner: false'],
  ] as const) {
    test(`stops with ${name}`, async () => {
      const { error } = await shop.run({ settings: `{ test: { ${setting} } }` });
      equal(error?.name, 'UnsupportedVitestSetting');
      ok(error.message.includes(name));
    });
  }

  for (const [definition, form] of [
    [`'packages/*'`, 'the directory or pattern "packages/*"'],
    [`'./tests'`, 'the directory or pattern "./tests"'],
    [`() => ({ test: {} })`, 'a function'],
    [`Promise.resolve({ test: {} })`, 'a promise'],
  ] as const) {
    test(`stops with a test project in the form of ${form}`, async () => {
      const { error } = await shop.run({
        settings: `{ test: { projects: [{ extends: true }, ${definition}] } }`,
      });
      equal(error?.name, 'UnsupportedTestProject');
      ok(error.message.startsWith(`test.projects[1]: tsmutant cannot instrument ${form}.`));
    });
  }
});

const activeMutant = JSON.stringify(join(import.meta.dirname, '../dev/active-mutant.ts'));

test('each test project gets the instrumented source', { skip }, async (context) => {
  const project = (tests: string): string =>
    `import base from '../../vitest.config.ts';
     const alias = { ...base.resolve.alias, '~lib': new URL('../../src/lib', import.meta.url).pathname };
     export default { ...base, resolve: { alias }, server: { fs: { strict: false } }, test: { ...base.test, ${tests} } };`;
  const shared = `setupFiles: [${activeMutant}, '../../tests/setup.ts'], globalSetup: ['../../tests/global-setup.ts']`;
  const shop = new Shop({
    'packages/named/package.json': '{ "name": "@shop/named", "type": "module" }',
    'packages/named/vitest.config.ts': project(
      `${shared}, tags: [{ name: 'slow' }], include: ['*.test.ts']`,
    ),
    'packages/named/checkout.test.ts': `import { total } from '@/checkout';
      test('has the tag of its config file', { tags: ['slow'] }, () => expect(total([1])).toBe(5));`,
    'packages/plain/package.json': '{ "type": "module" }',
    'packages/plain/vitest.config.ts': project(`${shared}, include: ['*.test.ts']`),
    'packages/plain/checkout.test.ts': `import { total } from '@/checkout';
      test('adds the tax', () => expect(total([2])).toBe(7));`,
  });
  context.after(() => shop.remove());
  const settings = `{
    test: {
      projects: [
        { extends: './vitest.config.ts', server: { fs: { strict: false } }, test: { name: 'inline', setupFiles: [${activeMutant}] } },
        './packages/named/vitest.config.ts',
        '<rootDir>/packages/plain/vitest.config.ts',
      ],
    },
  }`;
  const stock = await shop.run({ build: 'none', settings });
  equal(stock.error, null);
  deepEqual(stock.projects.toSorted(), ['@shop/named', 'inline', 'plain']);
  deepEqual([failedFiles(stock), stock.results.size], [[], 10]);
  const instrumented = await shop.run({ settings });
  equal(instrumented.error, null);
  deepEqual(instrumented.projects.toSorted(), stock.projects.toSorted());
  deepEqual(new Map([...instrumented.results].sort()), new Map([...stock.results].sort()));
  const mutant = shop.mutant('src/lib/price.ts', 'amount / 2');
  deepEqual(failedFiles(await shop.run({ settings, mutant })), [
    'packages/named/checkout.test.ts',
    'packages/plain/checkout.test.ts',
    'tests/actual.test.ts',
    'tests/checkout.test.ts',
    'tests/query.test.ts',
  ]);
});

test('a test project in a config file keeps its own name and root', { skip }, async (context) => {
  const shop = new Shop({
    'src/tax/vitest.config.ts': `export default {
      root: './rules',
      server: { fs: { strict: false } },
      test: { name: 'tax rules', globals: true, setupFiles: [${activeMutant}] },
    };`,
    'src/tax/rules/double.ts': 'export const double = (amount: number): number => amount * 2;\n',
    'src/tax/rules/double.test.ts': `import { double } from './double';
      test('doubles', () => expect(double(4)).toBe(8));`,
    'src/tax/outside.test.ts': `test('is outside the root', () => {});`,
  });
  context.after(() => shop.remove());
  const settings = `{ test: { projects: ['./src/tax/vitest.config.ts'] } }`;
  const stock = await shop.run({ build: 'none', settings });
  deepEqual([stock.error, stock.projects], [null, ['tax rules']]);
  const instrumented = await shop.run({ settings });
  deepEqual([instrumented.error, instrumented.projects], [null, stock.projects]);
  deepEqual(instrumented.results, stock.results);
  const mutant = shop.mutant('src/tax/rules/double.ts', 'amount / 2');
  deepEqual(failedFiles(await shop.run({ settings, mutant })), ['src/tax/rules/double.test.ts']);
});

test('stops with a config file that has its own test projects', { skip: skip || skipNested }, async (context) => {
  const shop = new Shop({
    'packages/all/vitest.config.ts': `export default { test: { projects: [{ test: { name: 'nested' } }] } };`,
  });
  context.after(() => shop.remove());
  const { error } = await shop.run({
    settings: `{ test: { projects: ['./packages/all/vitest.config.ts'] } }`,
  });
  equal(error?.name, 'UnsupportedTestProject');
  ok(error.message.includes('which has its own test.projects'));
});

test('a module that changed after the instrument command stops the run', { skip }, async (context) => {
  const shop = new Shop();
  context.after(() => shop.remove());
  shop.write('src/lib/tax.ts', 'export const tax = (amount: number): number => amount + 3;\n');
  const { failures } = await shop.run({ testFiles: ['tests/checkout.test.ts'] });
  match(failures.join('\n'), /src\/lib\/tax\.ts: the text in Vite is not the text/);
});

test('a script with a comment for its own source map keeps its results', { skip }, async (context) => {
  const map = Buffer.from('{"version":3,"sources":["a.ts"],"names":[],"mappings":"AAAA"}').toString('base64');
  const shop = new Shop({
    'src/generated.js': `export const one = 1;\n//# sourceMappingURL=data:application/json;base64,${map}\n`,
    'tests/generated.test.ts': `import { one } from '../src/generated.js';\ntest('one', () => expect(one).toBe(1));`,
  });
  context.after(() => shop.remove());
  const outcome = await shop.run({ testFiles: ['tests/generated.test.ts'] });
  equal(outcome.error, null);
  deepEqual([failedFiles(outcome), outcome.results.size], [[], 1]);
});

test('a loaded script that tsmutant cannot parse is named', { skip }, async (context) => {
  const shop = new Shop({
    'scripts/listed.js': 'export const = 1;',
    'tests/listed.test.ts': `import { one } from '../scripts/listed.js';\ntest('one', () => expect(one).toBe(1));`,
  });
  context.after(() => shop.remove());
  const { error } = await shop.run({
    settings: `{
      plugins: [{
        name: 'own-language',
        enforce: 'pre',
        transform: (code, id) => (id.endsWith('/listed.js') ? 'export const one = 1;' : undefined),
      }],
    }`,
    testFiles: ['tests/listed.test.ts'],
  });
  equal(error?.name, 'UninstrumentedModules');
  deepEqual(error.message.split('\n').slice(1), [join(shop.root, 'scripts/listed.js')]);
});

test('a manifest of another shape is named at its first wrong field', () => {
  const read = (manifest: object): string => {
    try {
      new InstrumentedSource(JSON.stringify(manifest), '/build', 'mutant');
    } catch (error) {
      ok(error instanceof MalformedInput);
      return error.message;
    }
    return 'accepted';
  };
  const module = { id: '/a.ts', baseline: { code: 'a', map: 'b' }, mutant: { code: 'a', map: 'b' } };
  const manifest = { modules: [module], unparsedModules: [], mutants: [{ id: 1 }] };
  equal(read(manifest), 'accepted');
  equal(
    read({ ...manifest, modules: [{ ...module, mutant: 'modules/0.mutant.js' }] }),
    'modules[0].mutant: expected an object',
  );
  equal(read({ ...manifest, unparsedModules: undefined }), 'unparsedModules: expected a list');
  equal(read({ ...manifest, mutants: [{ id: 0 }] }), 'mutants[0].id: expected a whole number above 0');
});

test('a run leaves the directory of the project as it was', { skip }, async (context) => {
  const shop = new Shop();
  context.after(() => shop.remove());
  const settings = `{ test: { experimental: { fsModuleCache: true }, cache: { dir: 'own-cache' } } }`;
  await shop.run({ settings, testFiles: ['none'] });
  const before = directoryState(shop.root);
  const outcome = await shop.run({ config: 'variant-1.config.ts' });
  equal(outcome.error, null);
  deepEqual(directoryState(shop.root), before);
});
