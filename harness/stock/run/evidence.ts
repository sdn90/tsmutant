import type { File, Suite, Test } from '@vitest/runner';
import { beforeAll, beforeEach } from 'vitest';

import type { EvidenceOutcome, TestId } from '../../protocol.ts';
import { missingTests } from '../../run/evidence.ts';
import { isRunnable, skipUnselected } from '../../run/spec-file.ts';
import { evidenceSwitch } from '../../run/switch.ts';
import { describeErrors, errorsOf, isTimeout, suitesWithErrors } from './failures.ts';
import { testHost } from './host.ts';
import type { EvidencePlan } from './plan.ts';
import type { RunRecord } from './setup.ts';
import { identifyTests } from './test-ids.ts';

function skipTestsNotStarted(suite: Suite): void {
  for (const task of suite.tasks) {
    if (task.type === 'suite') skipTestsNotStarted(task);
    if (task.result === undefined && isRunnable(task)) task.mode = 'skip';
  }
}

const isFinished = ({ result }: Test): boolean => result?.duration !== undefined;

export function recordEvidence(file: File, plan: EvidencePlan): RunRecord {
  const { selection, stepBudget, earlierTests, isLastProject } = plan;
  const knownFailing = new Set(plan.knownFailing);
  const running = new Map<Test, TestId>();
  let tests: ReadonlyMap<TestId, Test> = new Map();
  let ids: ReadonlyMap<Test, TestId> = new Map();
  let missing: readonly TestId[] = [];
  let isCollected = false;
  let isOverSteps = false;
  let hasFailure = false;
  const mutantSwitch = evidenceSwitch(plan.mutant, stepBudget.outsideTests, () => {
    if (!isOverSteps) testHost.writeErrorNow(plan.overrunSignal);
    isOverSteps = true;
  });

  beforeAll(() => {
    isCollected = true;
    tests = identifyTests(file, earlierTests);
    ids = new Map([...tests].map(([id, test]) => [test, id]));
    const earlier = new Set(earlierTests);
    missing = isLastProject ? missingTests(plan, tests).filter((id) => !earlier.has(id)) : [];
    if (missing.length > 0) return skipTestsNotStarted(file);
    if (selection.kind === 'whole') return;
    const selected = selection.tests.flatMap((id) => tests.get(id) ?? []);
    const { mode } = file;
    skipUnselected(file, new Set(selected));
    file.mode = mode;
  });

  beforeEach(({ task, skip }) => {
    for (const [test, id] of running) {
      if (!isFinished(test)) continue;
      running.delete(test);
      hasFailure ||= test.result?.state === 'fail' && !knownFailing.has(id);
    }
    if (hasFailure || isOverSteps) {
      skipTestsNotStarted(file);
      skip();
    }
    const id = ids.get(task)!;
    running.set(task, id);
    mutantSwitch.budget += stepBudget.tests[id] ?? 0;
  });

  const outcome = (): EvidenceOutcome => {
    if (isOverSteps) return { kind: 'over-budget', limit: 'steps' };
    if (missing.length > 0) return { kind: 'missing-tests', tests: missing };
    const failedTest = [...tests].find(
      ([id, test]) => test.result?.state === 'fail' && !knownFailing.has(id),
    );
    const [test, task] = failedTest ?? [null, suitesWithErrors(file)[0]];
    if (task === undefined) return { kind: 'passed' };
    const errors = errorsOf(task);
    return isTimeout(errors)
      ? { kind: 'over-budget', limit: 'wall-clock' }
      : { kind: 'failed', test, message: describeErrors(errors) };
  };

  return {
    mutantSwitch,
    tests: () => [...(isCollected ? tests : identifyTests(file, earlierTests)).keys()],
    result: () => ({ kind: 'evidence', outcome: outcome(), steps: mutantSwitch.steps }),
  };
}
