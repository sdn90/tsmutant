import type { Test } from '@vitest/runner';

import type { BaselineOutcome, BaselineTest, MutantId, Reach, TestId } from '../protocol.ts';
import type { VirtualClock } from '../realm/virtual-clock.ts';
import type { LifeCycleObserver, TestResult } from './life-cycle.ts';
import type { ReachRecorder } from './reach.ts';
import type { BaselineSwitch } from './switch.ts';

export const reachNothing: Reach = {
  reached: [],
  differing: [],
  steps: 0,
  evaluations: 0,
  timers: 0,
  isTimeSensitive: false,
};

const union = (left: readonly MutantId[], right: readonly MutantId[]): MutantId[] =>
  [...new Set([...left, ...right])].sort((first, second) => first - second);

export const combine = (left: Reach, right: Reach): Reach => {
  const deferred = union(left.deferred ?? [], right.deferred ?? []);
  return {
    reached: union(left.reached, right.reached),
    differing: union(left.differing, right.differing),
    ...(deferred.length > 0 && { deferred }),
    steps: left.steps + right.steps,
    evaluations: left.evaluations + right.evaluations,
    timers: left.timers + right.timers,
    isTimeSensitive: left.isTimeSensitive || right.isTimeSensitive,
  };
};

export class BaselineMeasurement implements LifeCycleObserver {
  readonly #recorder: ReachRecorder;
  readonly #mutantSwitch: BaselineSwitch;
  readonly #clock: VirtualClock;
  readonly #results = new Map<Test, TestResult>();
  readonly #reaches = new Map<Test, Reach>();
  readonly #concurrentGroups: (readonly Test[])[] = [];
  readonly #fileErrors: string[] = [];
  #outsideTests = reachNothing;

  constructor(recorder: ReachRecorder, mutantSwitch: BaselineSwitch, clock: VirtualClock) {
    this.#recorder = recorder;
    this.#mutantSwitch = mutantSwitch;
    this.#clock = clock;
  }

  readonly shouldStop = (): boolean => false;

  readonly unitStarted = (): void => {
    this.#outsideTests = combine(this.#outsideTests, this.#takeReach());
  };

  readonly testStarted = (): void => {};

  readonly unitFinished = (tests: readonly Test[], hasSuiteHooks: boolean): void => {
    const reach = this.#takeReach();
    const measured = tests.filter((test) => this.#results.get(test)?.outcome !== 'skipped');
    for (const test of measured) this.#reaches.set(test, reach);
    if (measured.length > 1) this.#concurrentGroups.push(measured);
    if (hasSuiteHooks || measured.length === 0) {
      this.#outsideTests = combine(this.#outsideTests, reach);
    }
  };

  readonly testFinished = (test: Test, result: TestResult): void => {
    this.#results.set(test, result);
  };

  readonly suiteFailed = (message: string): void => {
    this.#fileErrors.push(message);
  };

  outcome(tests: ReadonlyMap<TestId, Test>): BaselineOutcome {
    const ids = new Map([...tests].map(([id, test]) => [test, id]));
    return {
      kind: 'completed',
      tests: [...tests].map(([id, test]) => this.#describe(id, test)),
      outsideTests: combine(this.#outsideTests, this.#takeReach()),
      concurrentGroups: this.#concurrentGroups.map((group) =>
        group.map((test) => ids.get(test)!),
      ),
      fileErrors: this.#fileErrors,
    };
  }

  #describe(id: TestId, test: Test): BaselineTest {
    const result = this.#results.get(test) ?? { outcome: 'skipped' };
    if (result.outcome === 'skipped') return { id, outcome: 'skipped' };
    return { id, ...result, ...(this.#reaches.get(test) ?? reachNothing) };
  }

  #takeReach(): Reach {
    const { steps, evaluations, timers } = this.#mutantSwitch;
    const isTimeSensitive = this.#clock.takeTimeSensitivity();
    const reach = { ...this.#recorder.take(), steps, evaluations, timers, isTimeSensitive };
    this.#mutantSwitch.steps = 0;
    this.#mutantSwitch.evaluations = 0;
    this.#mutantSwitch.timers = 0;
    return reach;
  }
}
