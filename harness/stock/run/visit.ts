import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import type { File, Suite, Test } from '@vitest/runner';
import { afterAll, beforeAll, beforeEach } from 'vitest';

import {
  addObservedInputs,
  pauseObservedInputs,
  takeObservedInputs,
} from '../../observe/inputs.ts';
import type {
  EvidenceOutcome,
  MutantId,
  ObservedInputs,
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

const silencedRpcMethods = new Set<PropertyKey>([
  'onTaskUpdate',
  'onTaskArtifactRecord',
  'onUserConsoleLog',
  'onQueued',
  'onCollected',
  'onFinished',
  'onAfterSuiteRun',
  'onUnhandledError',
  'onAsyncLeaks',
  'onTestModuleDependencies',
  'onTestBenchmark',
  'ensureModuleGraphEntry',
  'snapshotSaved',
  'writeBenchmarkResult',
  'onCancel',
]);

const silencedRpcCall = Object.assign(() => Promise.resolve(undefined), {
  asEvent: () => undefined,
});

const silencedCountCall = Object.assign(() => Promise.resolve(0), {
  asEvent: () => 0,
});

function silenceChildIpc(): void {
  const workerState: unknown = Reflect.get(globalThis, '__vitest_worker__');
  if (typeof workerState === 'object' && workerState !== null) {
    const rpc: unknown = Reflect.get(workerState, 'rpc');
    if (typeof rpc === 'object' && rpc !== null) {
      const proxy = new Proxy(rpc, {
        get(target, prop, receiver) {
          if (prop === 'getCountOfFailedTests') return silencedCountCall;
          if (silencedRpcMethods.has(prop)) return silencedRpcCall;
          return Reflect.get(target, prop, receiver);
        },
      });
      const descriptor = Object.getOwnPropertyDescriptor(workerState, 'rpc');
      if (descriptor === undefined || descriptor.writable) {
        Reflect.set(workerState, 'rpc', proxy);
      } else if (descriptor.configurable) {
        Object.defineProperty(workerState, 'rpc', {
          value: proxy,
          writable: true,
          configurable: true,
          enumerable: descriptor.enumerable ?? true,
        });
      }
    }
  }
  if (typeof process.send === 'function') {
    process.send = () => false;
  }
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
  let pendingChild: { readonly addon: ForkAddon; readonly pid: number } | undefined;
  let visitAborted = false;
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
    const dir = pauseObservedInputs(() => mkdtempSync(join(tmpdir(), 'tsmutant-visit-')));
    const resultFile = join(dir, 'result.json');
    const started = performance.now();

    const pid = addon.forkProcess();
    if (pid === 0) {
      silenceChildIpc();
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

    let liveChildPid: number | undefined = pid;
    pendingChild = { addon, pid };
    try {
      const deadline = started + trial.wallClockLimitMs;
      while (!visitAborted) {
        const status = addon.waitChild(pid);
        if (status.exited) {
          liveChildPid = undefined;
          const wallMs = performance.now() - started;
          if (status.signal !== 0 || status.code !== 0) {
            return { outcome: { kind: 'needs-separate-load', reason: 'crashed' }, steps: 0, wallMs };
          }
          try {
            const text = pauseObservedInputs(() => readFileSync(resultFile, 'utf8'));
            const parsed = JSON.parse(text) as {
              readonly outcome: EvidenceOutcome;
              readonly steps: number;
              readonly observed: ObservedInputs;
            };
            addObservedInputs(parsed.observed);
            return { outcome: parsed.outcome, steps: parsed.steps, wallMs };
          } catch {
            return { outcome: { kind: 'needs-separate-load', reason: 'crashed' }, steps: 0, wallMs };
          }
        }
        if (performance.now() >= deadline) {
          addon.killChild(pid);
          liveChildPid = undefined;
          return {
            outcome: { kind: 'over-budget', limit: 'wall-clock' },
            steps: 0,
            wallMs: performance.now() - started,
          };
        }
        await sleepMs(1);
      }
      return {
        outcome: { kind: 'needs-separate-load', reason: 'crashed' },
        steps: 0,
        wallMs: performance.now() - started,
      };
    } finally {
      if (liveChildPid !== undefined) {
        addon.killChild(liveChildPid);
      }
      if (pendingChild?.pid === pid) pendingChild = undefined;
      pauseObservedInputs(() => rmSync(dir, { recursive: true, force: true }));
    }
  };

  const totalHookTimeoutMs = Math.max(
    30_000,
    plan.trials.reduce((sum, trial) => sum + trial.wallClockLimitMs, 0) + 10_000,
  );

  beforeAll(async () => {
    isCollected = true;
    tests = identifyTests(file, earlierTests);
    ids = new Map([...tests].map(([id, test]) => [test, id]));

    const addon = pauseObservedInputs(loadForkAddon);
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
    let unusableReason: 'active-handle' | 'crashed' | 'null-branch-failed' | undefined;

    for (const trial of plan.trials) {
      if (unusableReason !== undefined) {
        replies.push({
          mutant: trial.mutant,
          outcome: { kind: 'needs-separate-load', reason: unusableReason },
          steps: 0,
          wallMs: 0,
        });
        continue;
      }
      const res = await forkTrial(addon, trial, trial.mutant);
      if (res === 'child') return;

      if (res.outcome.kind === 'needs-separate-load') {
        if (replies.length === 0) {
          unusableReason =
            res.outcome.reason === 'active-handle' || res.outcome.reason === 'crashed'
              ? res.outcome.reason
              : 'null-branch-failed';
        }
        replies.push({ mutant: trial.mutant, ...res });
        continue;
      }

      if (res.outcome.kind !== 'passed' && !nullChecked) {
        nullChecked = true;
        const control = await forkTrial(addon, trial, 0);
        if (control === 'child') return;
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

    skipTestsNotStarted(file);
  }, totalHookTimeoutMs);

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
    if (activeChild === undefined) {
      visitAborted = true;
      if (pendingChild !== undefined) {
        pendingChild.addon.killChild(pendingChild.pid);
        pendingChild = undefined;
      }
      return;
    }
    const { addon, resultFile } = activeChild;
    const outcome = computeChildOutcome();
    const observed = takeObservedInputs();
    const result = JSON.stringify({ outcome, steps: mutantSwitch.steps, observed });
    try {
      pauseObservedInputs(() => writeFileSync(resultFile, result));
    } finally {
      addon.exitNow(0);
    }
  });

  return {
    mutantSwitch,
    tests: () => [...(isCollected ? tests : identifyTests(file, earlierTests)).keys()],
    result: () => ({ kind: 'visit', trials: replies }),
  };
}
