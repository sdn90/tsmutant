import type { Test, TestContext } from '@vitest/runner';

export class TestSignals {
  readonly #controllers = new WeakMap<Test, AbortController>();

  attach(context: TestContext): TestContext {
    const { signal: hookDeadlines } = context;
    let signal: AbortSignal | undefined;
    return Object.defineProperty(context, 'signal', {
      configurable: true,
      get: () =>
        (signal ??= AbortSignal.any([hookDeadlines, this.#controllerOf(context.task).signal])),
    });
  }

  abort(test: Test, reason: unknown): void {
    this.#controllerOf(test).abort(reason);
  }

  #controllerOf(test: Test): AbortController {
    let controller = this.#controllers.get(test);
    if (controller === undefined) {
      controller = new AbortController();
      this.#controllers.set(test, controller);
    }
    return controller;
  }
}
