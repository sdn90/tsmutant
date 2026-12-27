import type { Suite, Task, Test } from '@vitest/runner';

export type ConcurrencyLimiter = <Value>(work: () => Value | PromiseLike<Value>) => Promise<Value>;

export interface TaskUtilities {
  readonly getTests: (input: Task | readonly Task[]) => Test[];
  readonly getNames: (task: Task) => string[];
  readonly hasTests: (suite: Suite) => boolean;
  readonly partitionSuiteChildren: (suite: Suite) => Task[][];
  readonly limitConcurrency: (concurrency?: number) => ConcurrencyLimiter;
}

function getTests(input: Task | readonly Task[]): Test[] {
  const items = Array.isArray(input) ? input : [input];
  const tests: Test[] = [];
  for (const item of items) {
    if (item.type === 'test') {
      tests.push(item);
    } else {
      tests.push(...getTests(item.tasks));
    }
  }
  return tests;
}

function getNames(task: Task): string[] {
  const names = [task.name];
  let current: Task = task;
  while (current.suite !== undefined) {
    current = current.suite;
    if (current.name) names.unshift(current.name);
  }
  if (current !== task.file) names.unshift(task.file.name);
  return names;
}

function hasTests(suite: Suite): boolean {
  return suite.tasks.some(
    (task) => task.type === 'test' || (task.type === 'suite' && hasTests(task)),
  );
}

function partitionSuiteChildren(suite: Suite): Task[][] {
  const groups: Task[][] = [];
  for (const child of suite.tasks) {
    const current = groups.at(-1);
    if (current !== undefined && current[0]?.concurrent === child.concurrent) {
      current.push(child);
    } else {
      groups.push([child]);
    }
  }
  return groups;
}

function limitConcurrency(concurrency = Number.POSITIVE_INFINITY): ConcurrencyLimiter {
  let active = 0;
  const waiting: (() => void)[] = [];
  const finish = (): void => {
    active -= 1;
    const next = waiting.shift();
    if (next !== undefined) next();
  };
  const acquire = (): Promise<() => void> | (() => void) => {
    let released = false;
    const release = (): void => {
      if (released) return;
      released = true;
      finish();
    };
    if (active++ < concurrency) return release;
    return new Promise((resolve) => {
      waiting.push(() => resolve(release));
    });
  };
  return <Value>(work: () => Value | PromiseLike<Value>): Promise<Value> => {
    const run = (release: () => void): Promise<Value> => {
      try {
        const result = work();
        if (result !== null && typeof result === 'object' && 'then' in result && typeof result.then === 'function') {
          return Promise.resolve(result).finally(release);
        }
        release();
        return Promise.resolve(result);
      } catch (error) {
        release();
        return Promise.reject(error);
      }
    };
    const release = acquire();
    return release instanceof Promise ? release.then(run) : run(release);
  };
}

export const taskUtilities: TaskUtilities = {
  getTests,
  getNames,
  hasTests,
  partitionSuiteChildren,
  limitConcurrency,
};
