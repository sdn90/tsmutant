import type { Test } from '@vitest/runner';

import type { EvidenceCommand, EvidenceOutcome, TestId } from '../protocol.ts';
import type { LifeCycleObserver, TestResult } from './life-cycle.ts';

export class FirstFailure implements LifeCycleObserver {
  readonly shouldStop: () => boolean;
  readonly testStarted: (test: Test) => void;
  readonly #isKnownToFail: (test: Test) => boolean;
  #failure: { readonly test: Test | null; readonly message: string } | undefined;

  constructor(
    isInterrupted: () => boolean,
    isKnownToFail: (test: Test) => boolean,
    testStarted: (test: Test) => void,
  ) {
    this.testStarted = testStarted;
    this.#isKnownToFail = isKnownToFail;
    this.shouldStop = () => this.#failure !== undefined || isInterrupted();
  }

  readonly unitStarted = (): void => {};
  readonly unitFinished = (): void => {};

  readonly testFinished = (test: Test, result: TestResult): void => {
    if (result.outcome === 'failed' && !this.#isKnownToFail(test)) {
      this.#failure ??= { test, message: result.message };
    }
  };

  readonly suiteFailed = (message: string): void => {
    this.#failure ??= { test: null, message };
  };

  outcome(tests: ReadonlyMap<TestId, Test>): EvidenceOutcome {
    if (this.#failure === undefined) return { kind: 'passed' };
    const { test: failed, message } = this.#failure;
    const id = [...tests].find(([, test]) => test === failed)?.[0] ?? null;
    return { kind: 'failed', test: id, message };
  }
}

export const missingTests = (
  { selection, knownFailing }: Pick<EvidenceCommand, 'selection' | 'knownFailing'>,
  tests: ReadonlyMap<TestId, Test>,
): readonly TestId[] =>
  (selection.kind === 'whole' ? knownFailing : selection.tests).filter((id) => !tests.has(id));
