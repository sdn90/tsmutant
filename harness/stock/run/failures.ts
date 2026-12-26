import type { Suite, Task } from '@vitest/runner';

type TaskErrors = NonNullable<NonNullable<Task['result']>['errors']>;

const endedByTime =
  /^(?:Test|Hook) timed out in \d+ms\.|^The (?:setup|teardown) phase of ".+" hook timed out after \d+ms\./;

export const describeErrors = (errors: TaskErrors): string =>
  errors.map(({ name, message }) => `${name ?? 'Error'}: ${message}`).join('\n');

export const isTimeout = (errors: TaskErrors): boolean =>
  errors.some(({ message }) => endedByTime.test(message));

export const errorsOf = ({ result }: Task): TaskErrors => result?.errors ?? [];

export const suitesWithErrors = (suite: Suite): readonly Suite[] => [
  ...(errorsOf(suite).length > 0 ? [suite] : []),
  ...suite.tasks.flatMap((task) => (task.type === 'suite' ? suitesWithErrors(task) : [])),
];
