import type { TestModule, TestSpecification } from 'vitest/node';

import { flag } from '../../parse.ts';

export type SpecRun =
  | {
      readonly kind: 'finished';
      readonly testModule: TestModule;
      readonly unhandledErrors: readonly unknown[];
    }
  | {
      readonly kind: 'interrupted';
      readonly cause: 'canceled' | 'no result';
      readonly unhandledErrors: readonly unknown[];
    };

function latestResult({ project, moduleId }: TestSpecification): TestModule | undefined {
  const testModules = project.vitest.state.getTestModules([moduleId]);
  return testModules.find((testModule) => testModule.project === project);
}

export async function runSpec(specification: TestSpecification): Promise<SpecRun> {
  const { vitest } = specification.project;
  const earlier = latestResult(specification);
  const { unhandledErrors } = await vitest.runTestSpecifications([specification]);
  if (flag(Reflect.get(vitest, 'isCancelling'), 'vitest.isCancelling')) {
    return { kind: 'interrupted', cause: 'canceled', unhandledErrors };
  }
  const testModule = latestResult(specification);
  const isFinished =
    testModule !== undefined &&
    testModule !== earlier &&
    !['queued', 'pending'].includes(testModule.state());
  return isFinished
    ? { kind: 'finished', testModule, unhandledErrors }
    : { kind: 'interrupted', cause: 'no result', unhandledErrors };
}
