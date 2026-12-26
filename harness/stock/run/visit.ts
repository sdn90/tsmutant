import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import type { File, Suite, Test } from '@vitest/runner';
import { afterAll, beforeAll, beforeEach } from 'vitest';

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
import { isLoopQuietForFork, loadForkAddon, type ForkAddon } from '../snapshot/fork.ts';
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

const isFinished = ({ result }: Test): boolean => result?.duration !== undefined;
const sleepMs = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

interface ActiveChild {
  readonly addon: ForkAddon;
  readonly resultFile: string;
  readonly trial: VisitTrial;
}

export function recordVisit(file: File, plan: VisitPlan): RunRecord {
  const { earlierTests, isLastProject } = plan;
  const knownFailing = new Set(plan.knownFailing);
  const running = new Map<Test, TestId>();
  let tests: ReadonlyMap<TestId, Test> = new Map();
  let ids: ReadonlyMap<Test, TestId> = new Map();
  let missing: readonly TestId[] = [];
  let isCollected = false;
  let isOverSteps = false;
  let hasFailure = false;
  let activeChild: ActiveChild | undefined;
  const replies: VisitTrialReply[] = [];

  const mutantSwitch = evidenceSwitch(0, Number.POSITIVE_INFINITY, () => {
    if (!isOverSteps) testHost.writeErrorNow(plan.overrunSignal);
    isOverSteps = true;
  });

  const computeChildOutcome = (): EvidenceOutcome => {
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

  const forkTrial = async (
    addon: ForkAddon,
    trial: VisitTrial,
    activeMutant: MutantId | 0,
  ): Promise<{ readonly outcome: VisitTrialOutcome; readonly steps: number; readonly wallMs: number } | 'child'> => {
    if (!isLoopQuietForFork()) {
      return { outcome: { kind: 'needs-separate-load', reason: 'active-handle' }, steps: 0, wallMs: 0 };
    }
    const dir = mkdtempSync(join(tmpdir(), 'tsmutant-visit-'));
    const resultFile = join(dir, 'result.json');
    const started = performance.now();

    const pid = addon.forkProcess();
    if (pid === 0) {
      activeChild = { addon, resultFile, trial };
      mutantSwitch.active = activeMutant;
      mutantSwitch.steps = 0;
      mutantSwitch.budget = trial.stepBudget.outsideTests;
      isOverSteps = false;
      hasFailure = false;
      const earlier = new Set(earlierTests);
      missing = isLastProject
        ? missingTests({ selection: trial.selection, knownFailing: plan.knownFailing }, tests).filter(
            (id) => !earlier.has(id),
          )
        : [];
      if (missing.length > 0) {
        skipTestsNotStarted(file);
      } else if (trial.selection.kind === 'tests') {
        const selected = trial.selection.tests.flatMap((id) => tests.get(id) ?? []);
        const { mode } = file;
        skipUnselected(file, new Set(selected));
        file.mode = mode;
      }
      return 'child';
    }

    try {
      const deadline = started + trial.wallClockLimitMs;
      while (true) {
        const status = addon.waitChild(pid);
        if (status.exited) {
          const wallMs = performance.now() - started;
          if (status.signal !== 0 || status.code !== 0) {
            return { outcome: { kind: 'needs-separate-load', reason: 'crashed' }, steps: 0, wallMs };
          }
          try {
            const parsed = JSON.parse(readFileSync(resultFile, 'utf8')) as {
              readonly outcome: EvidenceOutcome;
              readonly steps: number;
            };
            return { outcome: parsed.outcome, steps: parsed.steps, wallMs };
          } catch {
            return { outcome: { kind: 'needs-separate-load', reason: 'crashed' }, steps: 0, wallMs };
          }
        }
        if (performance.now() >= deadline) {
          addon.killChild(pid);
          return {
            outcome: { kind: 'over-budget', limit: 'wall-clock' },
            steps: 0,
            wallMs: performance.now() - started,
          };
        }
        await sleepMs(1);
      }
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  };

  beforeAll(async () => {
    isCollected = true;
    tests = identifyTests(file, earlierTests);
    ids = new Map([...tests].map(([id, test]) => [test, id]));

    const addon = loadForkAddon();
    if (addon === null) {
      for (const trial of plan.trials) {
        replies.push({
          mutant: trial.mutant,
          outcome: { kind: 'needs-separate-load', reason: 'no-fork' },
          steps: 0,
          wallMs: 0,
        });
      }
      skipTestsNotStarted(file);
      return;
    }

    let nullChecked = false;
    let boundaryUsable = true;

    for (const trial of plan.trials) {
      if (!boundaryUsable) {
        replies.push({
          mutant: trial.mutant,
          outcome: { kind: 'needs-separate-load', reason: 'null-branch-failed' },
          steps: 0,
          wallMs: 0,
        });
        continue;
      }
      const res = await forkTrial(addon, trial, trial.mutant);
      if (res === 'child') return;

      if (res.outcome.kind !== 'passed' && res.outcome.kind !== 'needs-separate-load' && !nullChecked) {
        nullChecked = true;
        const control = await forkTrial(addon, trial, 0);
        if (control === 'child') return;
        if (control.outcome.kind !== 'passed') {
          boundaryUsable = false;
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

    skipTestsNotStarted(file);
  });

  beforeEach(({ task, skip }) => {
    if (activeChild === undefined) {
      skip();
      return;
    }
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
    mutantSwitch.budget += activeChild.trial.stepBudget.tests[id] ?? 0;
  });

  afterAll(() => {
    if (activeChild === undefined) return;
    const outcome = computeChildOutcome();
    try {
      writeFileSync(
        activeChild.resultFile,
        JSON.stringify({ outcome, steps: mutantSwitch.steps }),
      );
    } finally {
      activeChild.addon.exitNow(0);
    }
  });

  return {
    mutantSwitch,
    tests: () => [...(isCollected ? tests : identifyTests(file, earlierTests)).keys()],
    result: () => ({ kind: 'visit', trials: replies }),
  };
}
