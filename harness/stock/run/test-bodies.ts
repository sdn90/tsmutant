import type { Suite, Test, TestContext } from '@vitest/runner';
import { TestRunner } from 'vitest';

import { errorsOf } from './failures.ts';

type Body =
  | { readonly kind: 'started' }
  | { readonly kind: 'ended'; readonly errors: number };

const suitesBelow = (suite: Suite): readonly Suite[] => [
  suite,
  ...suite.tasks.flatMap((task) => (task.type === 'suite' ? suitesBelow(task) : [])),
];

export class TestBodies {
  readonly #bodies = new Map<Test, Body>();

  observe(file: Suite): void {
    for (const suite of suitesBelow(file)) {
      const { beforeEach, afterEach } = TestRunner.getSuiteHooks(suite);
      beforeEach.push(({ task }: TestContext) => {
        if ((task.suite ?? task.file) === suite) this.#bodies.set(task, { kind: 'started' });
      });
      afterEach.push(this.#end);
      afterEach.unshift(this.#end);
    }
  }

  hasAllErrorsOf(test: Test): boolean {
    const body = this.#bodies.get(test);
    return body?.kind === 'ended' && body.errors === errorsOf(test).length;
  }

  readonly #end = ({ task }: TestContext): void => {
    if (this.#bodies.get(task)?.kind !== 'started') return;
    this.#bodies.set(task, { kind: 'ended', errors: errorsOf(task).length });
  };
}
