import type { Test } from '@vitest/runner';

export class UnsupportedFeature extends Error {
  override name = 'UnsupportedFeature';
}

export class SpecSession {
  currentTest: Test | undefined;
  unsupportedReason: string | undefined;
  resetModules: () => void = () => {};
  #unhandledError: unknown;
  hasUnhandledError = false;

  start(resetModules: () => void): void {
    this.currentTest = undefined;
    this.unsupportedReason = undefined;
    this.resetModules = resetModules;
    this.#unhandledError = undefined;
    this.hasUnhandledError = false;
  }

  get unhandledError(): unknown {
    return this.#unhandledError;
  }

  readonly noteUnhandledError = (error: unknown): void => {
    if (this.hasUnhandledError) return;
    this.hasUnhandledError = true;
    this.#unhandledError = error;
  };

  readonly unsupported = (reason: string): never => {
    this.unsupportedReason ??= reason;
    throw new UnsupportedFeature(reason);
  };
}
