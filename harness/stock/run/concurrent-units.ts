import type { Suite, Task, Test } from '@vitest/runner';

import { testsBelow } from './test-ids.ts';

function groupsOfNeighbors({ tasks }: Suite): readonly (readonly Task[])[] {
  const groups: Task[][] = [];
  for (const task of tasks) {
    const group = groups.at(-1);
    if (group !== undefined && group[0]!.concurrent === task.concurrent) group.push(task);
    else groups.push([task]);
  }
  return groups;
}

export const concurrentUnits = (suite: Suite): readonly (readonly Test[])[] =>
  groupsOfNeighbors(suite).flatMap((group) =>
    group.length > 1 && group[0]!.concurrent === true
      ? [group.flatMap(testsBelow)]
      : group.flatMap((task) => (task.type === 'test' ? [[task]] : concurrentUnits(task))),
  );
