import type { File, Suite, Test } from '@vitest/runner';
import { afterAll, beforeAll, beforeEach } from 'vitest';

import { addObservedInputs, takeObservedInputs } from '../../observe/inputs.ts';
import type {
  EvidenceOutcome,
  MutantId,
  TestId,
  VisitTrial,
  VisitTrialOutcome,
  VisitTrialReply,
} from '../../protocol.ts';
import { missingTests } from '../../run/evidence.ts';
import { isRunnable, skipUnselected } from '../../run/spec-file.ts';
import { evidenceSwitch } from '../../run/switch.ts';
import { isLoopQuietForFork } from '../snapshot/fork.ts';
import { getTrialForkHost } from '../snapshot/trial-channel.ts';
import type { TrialForkHost, TrialForkResult } from '../snapshot/trial-channel.ts';
import { describeErrors, errorsOf, isTimeout, suitesWithErrors } from './failures.ts';
import { testHost } from './host.ts';
import type { VisitPlan } from './plan.ts';
import type { RunRecord } from './setup.ts';
import { identifyTests } from './test-ids.ts';

function skipTestsNotStarted(suite: Suite): void {
  for (const task of suite.tasks) {
    if (task.type === 'suite') skipTestsNotStarted(task);
    if (task.result === undefined && isRunnable(task)) task.mode = 'skip';
  }
}

function skipUnselectedUnstarted(
  suite: Suite,
  selected: ReadonlySet<Test>,
  currentTask: Test,
): void {
  for (const task of suite.tasks) {
    if (task.type === 'suite') {
      skipUnselectedUnstarted(task, selected, currentTask);
    } else if (
      task.result === undefined &&
      task !== currentTask &&
      isRunnable(task) &&
      !selected.has(task)
    ) {
      task.mode = 'skip';
    }
  }
}

const isFinished = ({ result }: Test): boolean => result?.duration !== undefined;

type UnusableReason = 'no-fork' | 'active-handle' | 'crashed' | 'null-branch-failed';

interface ActiveChild {
  readonly trial: VisitTrial;
  readonly finish: (result: TrialForkResult) => Promise<never>;
  readonly noteOverSteps: () => void;
  readonly unhandledErrors: () => readonly string[];
}

function readWorkerConfig(): { readonly hookSequence: unknown; readonly ignoreUnhandled: boolean } {
  const workerState: unknown = Reflect.get(globalThis, '__vitest_worker__');
  const config: unknown =
    typeof workerState === 'object' && workerState !== null
      ? Reflect.get(workerState, 'config')
      : undefined;
  const sequence: unknown =
    typeof config === 'object' && config !== null ? Reflect.get(config, 'sequence') : undefined;
  const hookSequence: unknown =
    typeof sequence === 'object' && sequence !== null ? Reflect.get(sequence, 'hooks') : undefined;
  const ignoreUnhandled =
    typeof config === 'object' &&
    config !== null &&
    Reflect.get(config, 'dangerouslyIgnoreUnhandledErrors') === true;
  return { hookSequence, ignoreUnhandled };
}

export function recordVisit(file: File, plan: VisitPlan): RunRecord {
  const { earlierTests, isLastProject } = plan;
  const knownFailing = new Set(plan.knownFailing);
  const { hookSequence, ignoreUnhandled } = readWorkerConfig();
  const running = new Map<Test, TestId>();
  const trunkRunning = new Map<Test, TestId>();
  const beforeAllTrials: VisitTrial[] = [];
  const byTest = new Map<TestId, VisitTrial[]>();
  const remainingTrials = new Set<VisitTrial>(plan.trials);
  const nullCheckedBoundaries = new Set<string>();
  const replies: VisitTrialReply[] = [];
  let tests: ReadonlyMap<TestId, Test> = new Map();
  let ids: ReadonlyMap<Test, TestId> = new Map();
  let missing: readonly TestId[] = [];
  let isCollected = false;
  let isOverSteps = false;
  let hasFailure = false;
  let activeChild: ActiveChild | undefined;
  let forkHost: TrialForkHost | undefined;
  let pendingKill: (() => void) | undefined;
  let unusableReason: UnusableReason | undefined;
  let visitAborted = false;

  const mutantSwitch = evidenceSwitch(0, Number.POSITIVE_INFINITY, () => {
    if (!isOverSteps) {
      activeChild?.noteOverSteps();
      testHost.writeErrorNow(plan.overrunSignal);
    }
    isOverSteps = true;
  });

  const flushRemaining = (reason: UnusableReason): void => {
    for (const trial of remainingTrials) {
      replies.push({
        mutant: trial.mutant,
        outcome: { kind: 'needs-separate-load', reason },
        steps: 0,
        wallMs: 0,
      });
    }
    remainingTrials.clear();
    byTest.clear();
  };

  const computeChildOutcome = (child: ActiveChild): EvidenceOutcome => {
    if (isOverSteps) return { kind: 'over-budget', limit: 'steps' };
    if (missing.length > 0) return { kind: 'missing-tests', tests: missing };
    const failedTest = [...tests].find(
      ([id, test]) => test.result?.state === 'fail' && !knownFailing.has(id),
    );
    const [test, task] = failedTest ?? [null, suitesWithErrors(file)[0]];
    if (task !== undefined) {
      const errors = errorsOf(task);
      return isTimeout(errors)
        ? { kind: 'over-budget', limit: 'wall-clock' }
        : { kind: 'failed', test, message: describeErrors(errors) };
    }
    const unhandled = ignoreUnhandled ? [] : child.unhandledErrors();
    if (unhandled.length > 0) {
      const [first] = unhandled;
      return first!.startsWith('StepBudgetExceeded: ')
        ? { kind: 'over-budget', limit: 'steps' }
        : { kind: 'failed', test: null, message: `Unhandled error: ${first}` };
    }
    return { kind: 'passed' };
  };

  const forkTrial = async (
    host: TrialForkHost,
    trial: VisitTrial,
    activeMutant: MutantId | 0,
    currentTask?: Test,
  ): Promise<
    { readonly outcome: VisitTrialOutcome; readonly steps: number; readonly wallMs: number } | 'child'
  > => {
    if (!isLoopQuietForFork()) {
      return {
        outcome: { kind: 'needs-separate-load', reason: 'active-handle' },
        steps: 0,
        wallMs: 0,
      };
    }

    const forked = host.forkTrial(trial.wallClockLimitMs);
    if (forked.role === 'child') {
      activeChild = {
        trial,
        finish: forked.finish,
        noteOverSteps: forked.noteOverSteps,
        unhandledErrors: forked.unhandledErrors,
      };
      mutantSwitch.active = activeMutant;
      mutantSwitch.steps = 0;
      isOverSteps = false;
      hasFailure = false;
      const earlier = new Set(earlierTests);
      missing = isLastProject
        ? missingTests({ selection: trial.selection, knownFailing: plan.knownFailing }, tests).filter(
            (id) => !earlier.has(id),
          )
        : [];
      if (currentTask === undefined) {
        mutantSwitch.budget = trial.stepBudget.outsideTests;
        if (missing.length > 0) {
          skipTestsNotStarted(file);
        } else if (trial.selection.kind === 'tests') {
          const selected = trial.selection.tests.flatMap((id) => tests.get(id) ?? []);
          const { mode } = file;
          skipUnselected(file, new Set(selected));
          file.mode = mode;
        }
      } else {
        const currentId = ids.get(currentTask)!;
        mutantSwitch.budget = trial.stepBudget.outsideTests + (trial.stepBudget.tests[currentId] ?? 0);
        running.clear();
        running.set(currentTask, currentId);
        if (missing.length > 0) {
          skipTestsNotStarted(file);
        } else if (trial.selection.kind === 'tests') {
          const selected = new Set(trial.selection.tests.flatMap((id) => tests.get(id) ?? []));
          skipUnselectedUnstarted(file, selected, currentTask);
        }
      }
      return 'child';
    }

    pendingKill = forked.kill;
    try {
      const result = await forked.wait();
      if (visitAborted) {
        return {
          outcome: { kind: 'needs-separate-load', reason: 'crashed' },
          steps: 0,
          wallMs: result.wallMs,
        };
      }
      if (result.kind === 'result') {
        addObservedInputs(result.result.observed);
        return {
          outcome: result.result.outcome,
          steps: result.result.steps,
          wallMs: result.wallMs,
        };
      }
      if (result.kind === 'timeout') {
        return {
          outcome: { kind: 'over-budget', limit: 'wall-clock' },
          steps: 0,
          wallMs: result.wallMs,
        };
      }
      return {
        outcome: { kind: 'needs-separate-load', reason: 'crashed' },
        steps: 0,
        wallMs: result.wallMs,
      };
    } finally {
      if (pendingKill === forked.kill) pendingKill = undefined;
    }
  };

  const runBoundary = async (
    host: TrialForkHost,
    boundaryKey: string,
    trials: readonly VisitTrial[],
    currentTask?: Test,
  ): Promise<'parent' | 'child'> => {
    for (const trial of trials) {
      remainingTrials.delete(trial);
      if (unusableReason !== undefined) {
        replies.push({
          mutant: trial.mutant,
          outcome: { kind: 'needs-separate-load', reason: unusableReason },
          steps: 0,
          wallMs: 0,
        });
        continue;
      }
      const res = await forkTrial(host, trial, trial.mutant, currentTask);
      if (res === 'child') return 'child';

      if (res.outcome.kind === 'needs-separate-load') {
        if (
          res.outcome.reason === 'active-handle' ||
          (res.outcome.reason === 'crashed' && replies.length === 0)
        ) {
          unusableReason = res.outcome.reason;
        }
        replies.push({ mutant: trial.mutant, ...res });
        continue;
      }

      if (res.outcome.kind !== 'passed' && !nullCheckedBoundaries.has(boundaryKey)) {
        nullCheckedBoundaries.add(boundaryKey);
        const control = await forkTrial(host, trial, 0, currentTask);
        if (control === 'child') return 'child';
        if (control.outcome.kind !== 'passed') {
          unusableReason = 'null-branch-failed';
          replies.push({
            mutant: trial.mutant,
            outcome: { kind: 'needs-separate-load', reason: 'null-branch-failed' },
            steps: 0,
            wallMs: res.wallMs,
          });
          continue;
        }
      }

      replies.push({ mutant: trial.mutant, ...res });
    }
    return 'parent';
  };

  const totalHookTimeoutMs = Math.max(
    30_000,
    plan.trials.reduce((sum, trial) => sum + trial.wallClockLimitMs, 0) * 2 + 10_000,
  );

  beforeAll(async () => {
    isCollected = true;
    tests = identifyTests(file, earlierTests);
    ids = new Map([...tests].map(([id, test]) => [test, id]));

    forkHost = getTrialForkHost();
    if (forkHost === undefined || (hookSequence !== undefined && hookSequence !== 'stack')) {
      flushRemaining('no-fork');
      skipTestsNotStarted(file);
      return;
    }

    for (const trial of plan.trials) {
      const target = trial.startBefore === undefined ? undefined : tests.get(trial.startBefore);
      if (trial.startBefore === undefined || target === undefined || !isRunnable(target)) {
        beforeAllTrials.push(trial);
      } else {
        const list = byTest.get(trial.startBefore);
        if (list === undefined) byTest.set(trial.startBefore, [trial]);
        else list.push(trial);
      }
    }

    if (beforeAllTrials.length > 0) {
      const role = await runBoundary(forkHost, '__beforeAll__', beforeAllTrials);
      if (role === 'child') return;
    }

    if (unusableReason !== undefined) {
      flushRemaining(unusableReason);
      skipTestsNotStarted(file);
      return;
    }
    if (remainingTrials.size === 0) {
      skipTestsNotStarted(file);
    }
  }, totalHookTimeoutMs);

  beforeEach(async ({ task, skip }) => {
    if (activeChild !== undefined) {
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
      if (
        activeChild.trial.selection.kind === 'tests' &&
        !activeChild.trial.selection.tests.includes(id)
      ) {
        skip();
      }
      if (!running.has(task)) {
        running.set(task, id);
        mutantSwitch.budget += activeChild.trial.stepBudget.tests[id] ?? 0;
      }
      return;
    }

    for (const [test, id] of trunkRunning) {
      if (!isFinished(test)) continue;
      trunkRunning.delete(test);
      if (test.result?.state === 'fail' && !knownFailing.has(id)) {
        unusableReason = 'null-branch-failed';
        flushRemaining(unusableReason);
        skipTestsNotStarted(file);
        skip();
      }
    }

    if (unusableReason !== undefined) {
      flushRemaining(unusableReason);
      skipTestsNotStarted(file);
      skip();
    }
    if (remainingTrials.size === 0) {
      skipTestsNotStarted(file);
      skip();
    }

    const id = ids.get(task)!;
    const trialsHere = byTest.get(id);
    if (trialsHere !== undefined && trialsHere.length > 0 && forkHost !== undefined) {
      byTest.delete(id);
      const role = await runBoundary(forkHost, id, trialsHere, task);
      if (role === 'child') return;
    }

    if (unusableReason !== undefined) {
      flushRemaining(unusableReason);
      skipTestsNotStarted(file);
      skip();
    }
    if (remainingTrials.size === 0) {
      skipTestsNotStarted(file);
      skip();
    }

    trunkRunning.set(task, id);
  }, totalHookTimeoutMs);

  afterAll(async () => {
    if (activeChild === undefined) {
      visitAborted = true;
      pendingKill?.();
      pendingKill = undefined;
      if (remainingTrials.size > 0) flushRemaining(unusableReason ?? 'null-branch-failed');
      return;
    }
    const child = activeChild;
    const outcome = computeChildOutcome(child);
    const observed = takeObservedInputs();
    await child.finish({ outcome, steps: mutantSwitch.steps, observed });
  });

  return {
    mutantSwitch,
    tests: () => [...(isCollected ? tests : identifyTests(file, earlierTests)).keys()],
    result: () => ({ kind: 'visit', trials: replies }),
  };
}
