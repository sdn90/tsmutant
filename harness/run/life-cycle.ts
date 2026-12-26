import type { File, Suite, Task, Test } from '@vitest/runner';

import type { FailedPart } from '../protocol.ts';
import type { VirtualClock } from '../realm/virtual-clock.ts';
import type { ProjectSettings } from '../settings/project-settings.ts';
import type { ProjectVitest, SpecRunner } from '../vitest/project-vitest.ts';
import type { SpecSession } from '../vitest/session.ts';
import type { SpecApi } from '../vitest/spec-api.ts';
import type { TestSignals } from '../vitest/test-signals.ts';
import { isRunnable } from './spec-file.ts';

export type TestResult =
  | { readonly outcome: 'skipped' }
  | { readonly outcome: 'passed'; readonly wallMs: number }
  | {
      readonly outcome: 'failed';
      readonly failedIn: FailedPart;
      readonly wallMs: number;
      readonly message: string;
    };

export interface LifeCycleObserver {
  readonly shouldStop: () => boolean;
  readonly unitStarted: () => void;
  readonly testStarted: (test: Test) => void;
  readonly unitFinished: (tests: readonly Test[], hasSuiteHooks: boolean) => void;
  readonly testFinished: (test: Test, result: TestResult) => void;
  readonly suiteFailed: (message: string) => void;
}

interface LifeCycleParts {
  readonly vitest: ProjectVitest;
  readonly settings: ProjectSettings;
  readonly session: SpecSession;
  readonly runner: SpecRunner;
  readonly signals: TestSignals;
  readonly handlerOf: SpecApi['handlerOf'];
  readonly observer: LifeCycleObserver;
  readonly clock: VirtualClock;
}

interface Cleanup {
  readonly run: () => unknown;
  readonly limitMs: number;
}
type TestHook = (context: Test['context']) => unknown;
type SuiteHook = (suite: Suite) => unknown;

interface TestInternals {
  readonly onFinished?: readonly TestHook[];
  readonly onFailed?: readonly TestHook[];
  readonly result?: { readonly pending?: boolean };
}
type EachHook = (context: Test['context'], suite: Suite) => unknown;

const cleanupTimeout = Symbol.for('VITEST_CLEANUP_TIMEOUT');
const hookTimeoutMessage = /^Hook timed out in /;

function timeoutError(subject: 'Test' | 'Hook', limitMs: number): Error {
  const kind = subject === 'Test' ? 'test' : 'hook';
  return new Error(
    `${subject} timed out in ${limitMs}ms.\nIf this is a long-running ${kind}, pass a timeout value as the last argument or configure it globally with "${kind}Timeout".`,
  );
}

export function errorMessage(error: unknown): string {
  if (Array.isArray(error)) return error.map(errorMessage).join('\n');
  try {
    return error instanceof Error ? `${error.name}: ${error.message}` : String(error);
  } catch {
    return 'an error that has no text';
  }
}

const collectionErrors = (task: Task): string[] =>
  (task.result?.errors ?? []).map(({ message }) => message);

const isThenable = (value: unknown): value is PromiseLike<unknown> =>
  typeof value === 'object' && value !== null && 'then' in value && typeof value.then === 'function';

export class LifeCycle {
  readonly #parts: LifeCycleParts;
  readonly #limit: ReturnType<ProjectVitest['utilities']['limitConcurrency']>;
  leftWorkRunning = false;

  constructor(parts: LifeCycleParts) {
    this.#parts = parts;
    this.#limit = parts.vitest.utilities.limitConcurrency(parts.settings.maxConcurrency);
  }

  async run(file: File): Promise<void> {
    await this.#parts.runner.openSnapshots(file.filepath);
    await this.#runSuite(file, false);
  }

  async #runSuite(suite: Suite, isInsideUnit: boolean): Promise<void> {
    const { observer } = this.#parts;
    if (suite.result?.state === 'fail') {
      this.#failSuite(collectionErrors(suite));
      return this.#skipAll(suite);
    }
    if (!isRunnable(suite)) return this.#skipAll(suite);

    const cleanups: Cleanup[] = [];
    try {
      let areHooksReady = true;
      try {
        for (const hook of this.#hooks(suite).beforeAll) {
          this.#keepCleanup(cleanups, hook, await this.#limit(() => (hook as SuiteHook)(suite)));
        }
      } catch (error) {
        areHooksReady = false;
        this.#failSuite(error);
        this.#skipAll(suite);
      }
      if (areHooksReady) await this.#runChildren(suite, isInsideUnit);
    } finally {
      try {
        for (const hook of this.#afterOrder(this.#hooks(suite).afterAll)) {
          await this.#limit(() => (hook as SuiteHook)(suite));
        }
        await this.#runCleanups(cleanups, undefined);
      } catch (error) {
        this.#failSuite(error);
      }
    }
    if (!this.#parts.settings.passWithNoTests && !this.#parts.vitest.utilities.hasTests(suite)) {
      observer.suiteFailed(`No test found in suite ${suite.name}`);
    }
  }

  async #runChildren(suite: Suite, isInsideUnit: boolean): Promise<void> {
    const { observer, settings, vitest } = this.#parts;
    for (const group of vitest.utilities.partitionSuiteChildren(suite)) {
      if (group[0]?.concurrent !== true) {
        for (const task of group) await this.#runTask(task, isInsideUnit);
        continue;
      }
      const limitGroup = vitest.utilities.limitConcurrency(settings.maxConcurrency);
      const isUnit = !isInsideUnit;
      if (isUnit) observer.unitStarted();
      await Promise.all(group.map((task) => limitGroup(() => this.#runTask(task, true))));
      if (isUnit) {
        observer.unitFinished(
          vitest.utilities.getTests(group),
          group.some((task) => this.#hasSuiteHooks(task)),
        );
      }
    }
  }

  async #runTask(task: Task, isInsideUnit: boolean): Promise<void> {
    if (task.type === 'suite') {
      if (!this.#parts.observer.shouldStop()) await this.#runSuite(task, isInsideUnit);
      return;
    }
    if (isInsideUnit) return this.#runTest(task);
    this.#parts.observer.unitStarted();
    await this.#runTest(task);
    this.#parts.observer.unitFinished([task], false);
  }

  async #runTest(test: Test): Promise<void> {
    const { observer, session, clock } = this.#parts;
    if (observer.shouldStop()) return;
    if (test.result?.state === 'fail') {
      const message = errorMessage(collectionErrors(test));
      return observer.testFinished(test, {
        outcome: 'failed',
        failedIn: 'outside-body',
        wallMs: 0,
        message,
      });
    }
    if (!isRunnable(test)) return observer.testFinished(test, { outcome: 'skipped' });

    const started = clock.now();
    session.currentTest = test;
    observer.testStarted(test);
    test.result = { state: 'run' };
    const { errors, failedIn } = await this.#attemptTest(test);
    errors.push(...(test.result.errors ?? []));
    session.currentTest = undefined;
    const wallMs = clock.now() - started;

    if ((test as TestInternals).result?.pending) {
      observer.testFinished(test, { outcome: 'skipped' });
    } else if (test.fails ? errors.length > 0 : errors.length === 0) {
      observer.testFinished(test, { outcome: 'passed', wallMs });
    } else {
      const message = test.fails ? 'Expect test to fail' : errorMessage(errors);
      observer.testFinished(test, { outcome: 'failed', failedIn, wallMs, message });
    }
  }

  async #attemptTest(
    test: Test,
  ): Promise<{ readonly errors: unknown[]; readonly failedIn: FailedPart }> {
    const { runner } = this.#parts;
    const suite = test.suite ?? test.file;
    const errors: unknown[] = [];
    const cleanups: Cleanup[] = [];
    let failedIn: FailedPart = 'body';
    const errorCount = (): number => errors.length + (test.result?.errors?.length ?? 0);
    const attempt = async (part: FailedPart, step: () => unknown): Promise<boolean> => {
      const errorsBefore = errorCount();
      let isComplete = true;
      try {
        await step();
      } catch (error) {
        this.#noteAbandonedHook(error);
        errors.push(error);
        isComplete = false;
      }
      if (part === 'outside-body' && errorCount() > errorsBefore) failedIn = part;
      return isComplete;
    };

    const isReady = await attempt('outside-body', async () => {
      runner.stock.onBeforeTryTask(test);
      for (const hook of this.#eachHooks(suite, 'beforeEach')) {
        this.#keepCleanup(cleanups, hook, await this.#limit(() => hook(test.context, suite)));
      }
    });
    if (isReady) {
      await attempt('body', async () => {
        await this.#limit(() => this.#callHandler(test));
        runner.stock.onAfterTryTask(test);
      });
    }
    await attempt('outside-body', async () => {
      for (const hook of this.#eachHooks(suite, 'afterEach')) {
        await this.#limit(() => hook(test.context, suite));
      }
      await this.#runCleanups(cleanups, test);
    });
    for (const hook of ((test as TestInternals).onFinished ?? []).toReversed()) {
      await attempt('outside-body', () => hook(test.context));
    }
    if (errors.length > 0 || test.result?.state === 'fail') {
      for (const hook of this.#afterOrder((test as TestInternals).onFailed ?? [])) {
        await attempt('outside-body', () => hook(test.context));
      }
    }
    return { errors, failedIn };
  }

  async #callHandler(test: Test): Promise<void> {
    const { tasks: collected } = this.#parts.vitest.runner.getCurrentSuite();
    const collectedBefore = collected.length;
    const settleAssertions = async (returned: unknown): Promise<void> => {
      await returned;
      const settled = await Promise.allSettled(test.promises ?? []);
      const rejected = settled.filter((assertion) => assertion.status === 'rejected');
      if (rejected.length > 0) throw rejected.map(({ reason }) => reason);
    };
    await this.#within(test.timeout, 'Test', test, () => {
      const returned = this.#parts.handlerOf(test)?.(test.context);
      const isOpen = isThenable(returned) || test.promises !== undefined;
      return isOpen ? settleAssertions(returned) : undefined;
    });
    if (collected.length > collectedBefore) {
      throw new Error('Calling the suite function inside test function is not allowed.');
    }
  }

  async #within(
    limitMs: number,
    subject: 'Test' | 'Hook',
    test: Test | undefined,
    work: () => unknown,
  ): Promise<void> {
    if (limitMs <= 0 || limitMs === Number.POSITIVE_INFINITY) {
      await work();
      return;
    }
    const { clock, signals } = this.#parts;
    const timeout = Promise.withResolvers<never>();
    const expire = (): void => {
      const error = timeoutError(subject, limitMs);
      if (test !== undefined) signals.abort(test, error);
      timeout.reject(error);
    };
    const started = clock.now();
    const deadline = clock.startTimer(() => {
      this.leftWorkRunning = true;
      expire();
    }, limitMs);
    try {
      const returned = work();
      if (isThenable(returned)) await Promise.race([returned, timeout.promise]);
    } finally {
      clock.stopTimer(deadline);
    }
    if (clock.now() - started >= limitMs) {
      expire();
      await timeout.promise;
    }
  }

  #skipAll(suite: Suite): void {
    for (const test of this.#parts.vitest.utilities.getTests(suite)) {
      this.#parts.observer.testFinished(test, { outcome: 'skipped' });
    }
  }

  #failSuite(error: unknown): void {
    this.#noteAbandonedHook(error);
    this.#parts.observer.suiteFailed(errorMessage(error));
  }

  #noteAbandonedHook(error: unknown): void {
    if (error instanceof Error && hookTimeoutMessage.test(error.message)) {
      this.leftWorkRunning = true;
    }
  }

  #hooks(suite: Suite): ReturnType<ProjectVitest['runner']['getHooks']> {
    return this.#parts.vitest.runner.getHooks(suite);
  }

  #hasSuiteHooks(task: Task): boolean {
    if (task.type === 'test') return false;
    const { beforeAll, afterAll } = this.#hooks(task);
    return (
      beforeAll.length > 0 ||
      afterAll.length > 0 ||
      task.tasks.some((child) => this.#hasSuiteHooks(child))
    );
  }

  #eachHooks(suite: Suite, name: 'beforeEach' | 'afterEach'): readonly EachHook[] {
    const own = this.#hooks(suite)[name] as EachHook[];
    if (suite === suite.file) return name === 'beforeEach' ? own : this.#afterOrder(own);
    const inherited = this.#eachHooks(suite.suite ?? suite.file, name);
    return name === 'beforeEach'
      ? [...inherited, ...own]
      : [...this.#afterOrder(own), ...inherited];
  }

  #afterOrder<Hook>(hooks: readonly Hook[]): readonly Hook[] {
    return this.#parts.settings.hookOrder === 'stack' ? hooks.toReversed() : hooks;
  }

  #keepCleanup(cleanups: Cleanup[], hook: object, returned: unknown): void {
    if (typeof returned !== 'function') return;
    const limitMs: unknown = Reflect.get(hook, cleanupTimeout);
    cleanups.push({
      run: returned as () => unknown,
      limitMs: typeof limitMs === 'number' ? limitMs : this.#parts.settings.hookTimeout,
    });
  }

  async #runCleanups(cleanups: readonly Cleanup[], test: Test | undefined): Promise<void> {
    for (const { run, limitMs } of this.#afterOrder(cleanups)) {
      await this.#limit(() => this.#within(limitMs, 'Hook', test, run));
    }
  }
}
