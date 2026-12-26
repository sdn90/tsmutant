import type { File, Suite, Test } from '@vitest/runner';

import type { TestId } from '../protocol.ts';
import type { ProjectVitest, SpecRunner } from '../vitest/project-vitest.ts';
import type { SpecApi } from '../vitest/spec-api.ts';
import type { SpecSession } from '../vitest/session.ts';

export interface SpecFile {
  readonly file: File;
  readonly tests: ReadonlyMap<TestId, Test>;
  readonly loadErrors: readonly string[];
}

export const isRunnable = (task: Test | Suite): boolean =>
  task.mode === 'run' || task.mode === 'queued';

function identifyTests(vitest: ProjectVitest, file: File): Map<TestId, Test> {
  const tests = new Map<TestId, Test>();
  for (const test of vitest.utilities.getTests(file)) {
    const name = vitest.utilities.getNames(test).slice(1).join(' > ').toWellFormed();
    let id = name;
    for (let occurrence = 2; tests.has(id); occurrence += 1) id = `${name} #${occurrence}`;
    tests.set(id, test);
  }
  return tests;
}

function refuseUnsupportedTasks(
  suite: Suite,
  handlerOf: SpecApi['handlerOf'],
  session: SpecSession,
): void {
  if (suite.shuffle) session.unsupported('describe.shuffle');
  for (const task of suite.tasks) {
    if (task.type === 'suite') {
      refuseUnsupportedTasks(task, handlerOf, session);
    } else if (isRunnable(task)) {
      if (task.retry) session.unsupported('test option retry');
      if (task.repeats) session.unsupported('test option repeats');
      if (handlerOf(task) === undefined) {
        session.unsupported('a test function that does not come from the vitest import');
      }
    }
  }
}

export async function collectSpecFile(
  vitest: ProjectVitest,
  session: SpecSession,
  handlerOf: SpecApi['handlerOf'],
  runner: SpecRunner['stock'],
  path: string,
): Promise<SpecFile> {
  const [file] = await vitest.runner.collectTests([path], runner as never);
  if (file === undefined) throw new Error(`vitest did not collect ${path}`);
  if (session.unsupportedReason === undefined) {
    refuseUnsupportedTasks(file, handlerOf, session);
  }
  return {
    file,
    tests: identifyTests(vitest, file),
    loadErrors: (file.result?.errors ?? []).map(({ message }) => message),
  };
}

export function skipUnselected(suite: Suite, selected: ReadonlySet<Test>): void {
  for (const task of suite.tasks) {
    if (task.type === 'suite') {
      if (isRunnable(task)) skipUnselected(task, selected);
    } else if (isRunnable(task) && !selected.has(task)) {
      task.mode = 'skip';
    }
  }
  if (suite.tasks.length > 0 && !suite.tasks.some(isRunnable)) suite.mode = 'skip';
}
