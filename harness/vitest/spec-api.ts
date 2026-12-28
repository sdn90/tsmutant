import type { Test, TestAPI, TestContext } from '@vitest/runner';

import type { ProjectVitest } from './project-vitest.ts';
import type { SpecSession } from './session.ts';

type TestHandler = (context: TestContext) => unknown;

export interface SpecApi {
  readonly harnessModule: (specifier: string) => object | undefined;
  readonly handlerOf: (test: Test) => TestHandler | undefined;
  readonly registerGlobals: () => void;
}

const unsupportedMockCalls = [
  'mock',
  'unmock',
  'doMock',
  'doUnmock',
  'hoisted',
  'importActual',
  'importMock',
  'mockObject',
  'dynamicImportSettled',
];
const unsupportedExports = [
  'aroundAll',
  'aroundEach',
  'bench',
  'BenchmarkRunner',
  'EvaluatedModules',
  'inject',
  'recordArtifact',
  'Snapshots',
  'TestRunner',
];
const unsupportedTestBuilders = ['extend', 'override', 'scoped', 'aroundEach', 'aroundAll'];
const processWideExpectChanges = ['addEqualityTesters', 'addSnapshotSerializer'];
const unsupportedGlobalHooks = ['aroundAll', 'aroundEach'] as const;
const globalApiNames = [
  'suite',
  'test',
  'describe',
  'it',
  'chai',
  'expect',
  'assert',
  'expectTypeOf',
  'assertType',
  'vitest',
  'vi',
  'beforeAll',
  'afterAll',
  'beforeEach',
  'afterEach',
  'onTestFinished',
  'onTestFailed',
] as const;
const vitestSpecifiers = new Set(['vitest', 'vite-plus/test']);
const replacedByHarness = /^(?:vitest\/|@vitest\/runner(?:\/|$)|vite-plus\/test\/)/;

export function createSpecApi(vitest: ProjectVitest, session: SpecSession): SpecApi {
  const { index, runner } = vitest;
  const handlers = new WeakMap<Test, TestHandler>();

  const refusals = (owner: string, names: readonly string[]): Record<string, () => never> =>
    Object.fromEntries(names.map((name) => [name, () => session.unsupported(`${owner}${name}`)]));

  function collectTest(this: object, name: string, ...rest: [unknown?, unknown?]): void {
    if (session.currentTest !== undefined) {
      throw new Error('Calling the test function inside another test function is not allowed.');
    }
    const suite = runner.getCurrentSuite();
    const { fn: collect } = suite.test as unknown as { fn: typeof collectTest };
    collect.call(this, name, ...rest);
    const test = suite.tasks.at(-1);
    const handler = rest.find((argument) => typeof argument === 'function');
    if (test?.type === 'test' && handler !== undefined) {
      handlers.set(test, handler as TestHandler);
    }
  }
  const test = runner.createTaskCollector(collectTest) as unknown as TestAPI;
  const builderRefusals = refusals('test.', unsupportedTestBuilders);
  Object.assign(collectTest, builderRefusals);
  Object.assign(test, builderRefusals);

  const { expect: stockExpect } = index;
  type Expect = typeof stockExpect;
  const attached = (...[value, message]: Parameters<Expect>): ReturnType<Expect> => {
    const assertion = stockExpect(value, message);
    if (session.currentTest === undefined) return assertion;
    return (assertion as unknown as { withTest(test: Test): ReturnType<Expect> }).withTest(
      session.currentTest,
    );
  };
  Object.assign(stockExpect, {
    soft: (...values: Parameters<Expect>) =>
      (
        attached(...values) as unknown as { withContext(context: object): ReturnType<Expect> }
      ).withContext({ soft: true }),
    poll(...values: Parameters<Expect['poll']>) {
      const { currentTest } = session;
      if (currentTest === undefined) {
        throw new Error('expect.poll() must be called inside a test');
      }
      stockExpect.setState({ assertionCalls: stockExpect.getState().assertionCalls + 1 });
      return currentTest.context.expect.poll(...values);
    },
    ...refusals('expect.', processWideExpectChanges),
  });
  const expect = new Proxy(stockExpect, {
    apply: (_target, _receiver, values) => attached(...(values as Parameters<Expect>)),
  });

  const { vi } = index;
  Object.assign(vi, refusals('vi.', unsupportedMockCalls), {
    resetModules() {
      session.resetModules();
      return vi;
    },
  });

  const testHook =
    (name: 'onTestFinished' | 'onTestFailed') =>
    (handler: () => void, timeout?: number): void => {
      if (session.currentTest === undefined) {
        throw new Error(`Hook ${name}() can only be called inside a test`);
      }
      session.currentTest.context[name](handler, timeout);
    };

  const vitestModule = {
    afterAll: runner.afterAll,
    afterEach: runner.afterEach,
    assert: index.assert,
    assertType: index.assertType,
    beforeAll: runner.beforeAll,
    beforeEach: runner.beforeEach,
    chai: index.chai,
    createExpect: index.createExpect,
    describe: runner.describe,
    expect,
    expectTypeOf: index.expectTypeOf,
    it: test,
    onTestFailed: testHook('onTestFailed'),
    onTestFinished: testHook('onTestFinished'),
    should: index.should,
    suite: runner.suite,
    test,
    vi,
    vitest: vi,
  };
  for (const name of unsupportedExports) {
    Object.defineProperty(vitestModule, name, {
      get: () => session.unsupported(`vitest export ${name}`),
    });
  }

  return {
    harnessModule(specifier) {
      if (vitestSpecifiers.has(specifier)) return vitestModule;
      if (replacedByHarness.test(specifier)) return session.unsupported(`import of ${specifier}`);
      return undefined;
    },
    handlerOf: (collected) => handlers.get(collected),
    registerGlobals() {
      for (const name of globalApiNames) {
        Object.defineProperty(globalThis, name, {
          configurable: true,
          writable: true,
          value: vitestModule[name],
        });
      }
      for (const name of unsupportedGlobalHooks) {
        Object.defineProperty(globalThis, name, {
          configurable: true,
          writable: true,
          value: () => session.unsupported(`vitest export ${name}`),
        });
      }
    },
  };
}
