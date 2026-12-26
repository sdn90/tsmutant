import type { Suite, Task, Test } from '@vitest/runner';

import type { TestId } from '../../protocol.ts';

export const testsBelow = (task: Task): readonly Test[] =>
  task.type === 'test' ? [task] : task.tasks.flatMap(testsBelow);

const namesBelowFile = (task: Task): readonly string[] =>
  task.suite === undefined || task.suite === task.file
    ? [task.name]
    : [...namesBelowFile(task.suite), task.name];

export function identifyTests(
  file: Suite,
  earlierTests: readonly TestId[],
): ReadonlyMap<TestId, Test> {
  const used = new Set(earlierTests);
  const tests = new Map<TestId, Test>();
  for (const test of testsBelow(file)) {
    const name = namesBelowFile(test).join(' > ').toWellFormed();
    let id = name;
    for (let occurrence = 2; used.has(id); occurrence += 1) id = `${name} #${occurrence}`;
    used.add(id);
    tests.set(id, test);
  }
  return tests;
}
