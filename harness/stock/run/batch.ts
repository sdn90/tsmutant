import type { File, Suite, Test } from '@vitest/runner';
import { beforeAll, beforeEach } from 'vitest';

import type { BatchMutant, BatchMutantResult, EvidenceOutcome, TestId } from '../../protocol.ts';
import { isRunnable, skipUnselected } from '../../run/spec-file.ts';
import { evidenceSwitch } from '../../run/switch.ts';
import { describeErrors, errorsOf, isTimeout, suitesWithErrors } from './failures.ts';
import { testHost } from './host.ts';
import type { EvidenceBatchPlan } from './plan.ts';
import type { RunRecord } from './setup.ts';
import { identifyTests } from './test-ids.ts';

interface MutantState {
  readonly spec: BatchMutant;
  readonly knownFailing: ReadonlySet<TestId>;
  outcome: EvidenceOutcome | null;
  decidedOnTest: TestId | undefined;
  decidedAtRepeat: number;
  steps: number;
  missing: readonly TestId[];
}

function skipAll(suite: Suite): void {
  for (const task of suite.tasks) {
    if (task.type === 'suite') skipAll(task);
    if (isRunnable(task)) task.mode = 'skip';
  }
}

function hasUnsupportedTestOptions(test: Test): boolean {
  return Boolean(test.concurrent) || (test.repeats ?? 0) > 0 || Boolean(test.retry);
}

export function recordEvidenceBatch(file: File, plan: EvidenceBatchPlan): RunRecord {
  const { earlierTests, isLastProject } = plan;
  const states: MutantState[] = plan.mutants.map((spec) => ({
    spec,
    knownFailing: new Set(spec.knownFailing),
    outcome: null,
    decidedOnTest: undefined,
    decidedAtRepeat: 0,
    steps: 0,
    missing: [],
  }));
  let tests: ReadonlyMap<TestId, Test> = new Map();
  let ids: ReadonlyMap<Test, TestId> = new Map();
  const schedules = new Map<Test, readonly (MutantState | null)[]>();
  const poisonedTests = new Set<TestId>();
  let isCollected = false;
  let isAborted = false;
  let isOverSteps = false;

  const mutantSwitch = evidenceSwitch(0, Number.POSITIVE_INFINITY, () => {
    if (!isOverSteps) testHost.writeErrorNow(plan.overrunSignal);
    isOverSteps = true;
  });

  beforeAll(() => {
    isCollected = true;
    tests = identifyTests(file, earlierTests);
    ids = new Map([...tests].map(([id, test]) => [test, id]));
    const earlier = new Set(earlierTests);
    const neededTests = new Set<Test>();
    const perTest = new Map<Test, MutantState[]>();

    for (const state of states) {
      const wanted =
        state.spec.selection.kind === 'whole'
          ? [...tests.keys()]
          : state.spec.selection.tests;
      const missing = isLastProject
        ? wanted.filter((id) => !tests.has(id) && !earlier.has(id))
        : [];
      if (missing.length > 0) {
        state.missing = missing;
        continue;
      }
      for (const id of wanted) {
        const test = tests.get(id);
        if (test === undefined || !isRunnable(test)) continue;
        if (hasUnsupportedTestOptions(test)) {
          isAborted = true;
          skipAll(file);
          return;
        }
        neededTests.add(test);
        const list = perTest.get(test);
        if (list === undefined) perTest.set(test, [state]);
        else list.push(state);
      }
    }

    const { mode } = file;
    skipUnselected(file, neededTests);
    file.mode = mode;

    for (const [test, mutantsForTest] of perTest) {
      const schedule: (MutantState | null)[] = [...mutantsForTest, null];
      schedules.set(test, schedule);
      test.repeats = schedule.length - 1;
    }
  });

  beforeEach(({ task, onTestFinished }) => {
    const schedule = schedules.get(task);
    if (schedule === undefined || isAborted) return;
    const id = ids.get(task)!;
    const repeatIndex = task.result?.repeatCount ?? 0;
    const entry = schedule[repeatIndex] ?? null;

    if (task.result !== undefined) {
      task.result.state = 'run';
      delete task.result.errors;
    }
    isOverSteps = false;
    mutantSwitch.steps = 0;
    if (entry === null) {
      mutantSwitch.active = 0;
      mutantSwitch.budget = Number.POSITIVE_INFINITY;
    } else {
      mutantSwitch.active = entry.spec.mutant;
      mutantSwitch.budget =
        entry.spec.stepBudget.outsideTests + (entry.spec.stepBudget.tests[id] ?? 0);
    }

    onTestFinished(() => {
      mutantSwitch.active = 0;
      mutantSwitch.budget = Number.POSITIVE_INFINITY;
      const rawFailed = task.result?.state === 'fail';
      const failed = task.fails ? !rawFailed : rawFailed;
      const errors = errorsOf(task);

      if (entry === null) {
        if (failed) poisonedTests.add(id);
        if (task.result !== undefined) {
          task.result.state = task.fails ? 'fail' : 'pass';
          delete task.result.errors;
        }
        return;
      }

      entry.steps += mutantSwitch.steps;
      if (entry.outcome === null) {
        if (isOverSteps) {
          entry.outcome = { kind: 'over-budget', limit: 'steps' };
          entry.decidedOnTest = id;
          entry.decidedAtRepeat = repeatIndex;
        } else if (failed && !entry.knownFailing.has(id)) {
          entry.outcome = isTimeout(errors)
            ? { kind: 'over-budget', limit: 'wall-clock' }
            : { kind: 'failed', test: id, message: describeErrors(errors) };
          entry.decidedOnTest = id;
          entry.decidedAtRepeat = repeatIndex;
        }
      }
      isOverSteps = false;
      if (task.result !== undefined) {
        task.result.state = 'pass';
        delete task.result.errors;
      }
    });
  });

  const results = (): readonly BatchMutantResult[] => {
    if (isAborted || suitesWithErrors(file).length > 0) {
      return states.map(({ spec, steps }) => ({ mutant: spec.mutant, outcome: null, steps }));
    }
    return states.map((state) => {
      if (state.missing.length > 0) {
        return {
          mutant: state.spec.mutant,
          outcome: { kind: 'missing-tests', tests: state.missing },
          steps: state.steps,
        };
      }
      if (state.outcome !== null) {
        const isPoisoned =
          state.decidedAtRepeat > 0 &&
          state.decidedOnTest !== undefined &&
          poisonedTests.has(state.decidedOnTest);
        return {
          mutant: state.spec.mutant,
          outcome: isPoisoned ? null : state.outcome,
          steps: state.steps,
        };
      }
      return {
        mutant: state.spec.mutant,
        outcome: { kind: 'passed' },
        steps: state.steps,
      };
    });
  };

  return {
    mutantSwitch,
    tests: () => [...(isCollected ? tests : identifyTests(file, earlierTests)).keys()],
    result: () => ({ kind: 'evidence-batch', results: results() }),
  };
}
