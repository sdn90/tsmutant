import { AsyncResource } from 'node:async_hooks';
import { addAbortListener } from 'node:events';
import { promisify } from 'node:util';

import { stopImmediate, stopTimer } from './clock.ts';
import type { VirtualClock, VirtualTimer } from './virtual-clock.ts';

export interface RunImmediates {
  readonly forget: () => void;
  readonly stopAll: () => void;
}

export function trackImmediates(): RunImmediates {
  const { setImmediate } = globalThis;
  const immediates: NodeJS.Immediate[] = [];
  const setTrackedImmediate = (...values: Parameters<typeof setImmediate>): NodeJS.Immediate => {
    const immediate = setImmediate(...values);
    immediates.push(immediate);
    return immediate;
  };
  Object.assign(globalThis, {
    setImmediate: Object.defineProperties(
      setTrackedImmediate,
      Object.getOwnPropertyDescriptors(setImmediate),
    ),
  });

  const forget = (): void => {
    immediates.length = 0;
  };
  return {
    forget,
    stopAll() {
      immediates.forEach(stopImmediate);
      forget();
    },
  };
}

type Callback = (...values: unknown[]) => void;
type SleepOptions = { readonly signal?: AbortSignal; readonly ref?: boolean };

const longestDelayMs = 2 ** 31 - 1;
const longestSignalDelayMs = 2 ** 32 - 1;
const ownDestroy = { requireManualDestroy: true } as const;

const AbortError: Function = await process
  .getBuiltinModule('node:timers/promises')
  .setTimeout(0, Error, { signal: AbortSignal.abort() })
  .catch(({ constructor }: Error) => constructor);

const abortError = (signal: AbortSignal): Error =>
  Reflect.construct(AbortError, [undefined, { cause: signal.reason }]);

function finallyLikeNode<Value>(promise: Promise<Value>, onSettled: () => void): Promise<Value> {
  return new Promise((resolve, reject) => {
    new Promise<Value>((settle, refuse) => void promise.then(settle, refuse))
      .finally(onSettled)
      .then(resolve, reject);
  });
}

const isTimerDelay = (value: unknown): value is number | undefined =>
  value === undefined || typeof value === 'number';

const isSleepOptions = (value: unknown): value is SleepOptions => {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return false;
  const { signal, ref } = value as Record<string, unknown>;
  return (
    (signal === undefined || signal instanceof AbortSignal) &&
    (ref === undefined || typeof ref === 'boolean')
  );
};

function effectiveDelay(value: unknown): number {
  const delay = (value as number) * 1;
  if (delay > longestDelayMs) {
    process.emitWarning(
      `${delay} does not fit into a 32-bit signed integer.\nTimeout duration was set to 1.`,
      'TimeoutOverflowWarning',
    );
  }
  return delay >= 1 && delay <= longestDelayMs ? Math.trunc(delay) : 1;
}

export function installVirtualTimers(clock: VirtualClock, timerStarted: () => void): void {
  const timers = process.getBuiltinModule('node:timers');
  const promises = process.getBuiltinModule('node:timers/promises');
  const real = {
    setTimeout: timers.setTimeout,
    setInterval: timers.setInterval,
    sleep: promises.setTimeout,
    intervals: promises.setInterval,
    schedulerWait: promises.scheduler.wait,
    abortSignalTimeout: AbortSignal.timeout,
    activeResources: process.getActiveResourcesInfo,
  };
  const timeoutsByNumber = new Map<string, Timeout>();

  class Timeout extends AsyncResource {
    readonly #callback: Callback;
    readonly #values: readonly unknown[];
    readonly #delayMs: number;
    readonly #repeats: boolean;
    #timer: VirtualTimer | undefined;
    #state: 'started' | 'fired' | 'closed' = 'started';
    #hasRef: boolean;
    #hasNumber = false;

    constructor(
      callback: Callback,
      delay: unknown,
      values: readonly unknown[],
      repeats: boolean,
      hasRef = true,
    ) {
      super('Timeout', ownDestroy);
      this.#callback = callback;
      this.#values = values;
      this.#delayMs = effectiveDelay(delay);
      this.#repeats = repeats;
      this.#hasRef = hasRef;
      timerStarted();
      this.#start();
    }

    refresh(): this {
      if (this.#state === 'closed') return this;
      if (this.#state === 'fired') Object.assign(this, new AsyncResource('Timeout', ownDestroy));
      this.#state = 'started';
      this.#start();
      return this;
    }

    close(): this {
      this.#stop();
      if (this.#state === 'started') this.#end();
      this.#state = 'closed';
      return this;
    }

    ref(): this {
      this.#hasRef = true;
      return this;
    }

    unref(): this {
      this.#hasRef = false;
      return this;
    }

    hasRef(): boolean {
      return this.#hasRef;
    }

    [Symbol.toPrimitive](): number {
      if (!this.#hasNumber) timeoutsByNumber.set(String(this.asyncId()), this);
      this.#hasNumber = true;
      return this.asyncId();
    }

    [Symbol.dispose](): void {
      this.close();
    }

    #start(startedMs?: number): void {
      this.#stop();
      const fire = (): void => this.runInAsyncScope(this.#fire, this);
      this.#timer = clock.startTimer(fire, this.#delayMs, startedMs, () => this.#hasRef);
    }

    #end(): void {
      timeoutsByNumber.delete(String(this.asyncId()));
      this.emitDestroy();
    }

    #stop(): void {
      if (this.#timer !== undefined) clock.stopTimer(this.#timer);
      this.#timer = undefined;
    }

    #fire(): void {
      this.#timer = undefined;
      const startedMs = clock.now();
      try {
        Reflect.apply(this.#callback, this, this.#values);
      } finally {
        if (this.#state === 'started') {
          if (this.#repeats) this.#start(startedMs);
          else if (this.#timer === undefined) {
            this.#end();
            this.#state = 'fired';
          }
        }
      }
    }
  }

  const stop = (handle?: unknown): void => {
    const timeout =
      typeof handle === 'number' || typeof handle === 'string'
        ? timeoutsByNumber.get(String(handle))
        : handle;
    if (timeout instanceof Timeout) timeout.close();
    else stopTimer(handle as NodeJS.Timeout);
  };

  const sleep = (delay?: unknown, value?: unknown, options: unknown = {}): Promise<unknown> => {
    if (!isTimerDelay(delay) || !isSleepOptions(options) || options.signal?.aborted) {
      return real.sleep(delay as number, value, options as never);
    }
    const { signal, ref } = options;
    const { promise, resolve, reject } = Promise.withResolvers<unknown>();
    const timeout = new Timeout(resolve, delay, [value], false, ref);
    if (signal === undefined) return promise;
    const abortListener = addAbortListener(signal, () => {
      timeout.close();
      reject(abortError(signal));
    });
    return finallyLikeNode(promise, () => abortListener[Symbol.dispose]());
  };

  async function* intervals(delay?: unknown, value?: unknown, options: unknown = {}) {
    if (!isTimerDelay(delay) || !isSleepOptions(options)) {
      return yield* real.intervals(delay as number, value, options as never);
    }
    const { signal, ref } = options;
    if (signal?.aborted) throw abortError(signal);
    let ticks = 0;
    let wake = (_refusal?: Promise<never>): void => {};
    const tick = (): void => {
      ticks += 1;
      wake();
    };
    const timeout = new Timeout(tick, delay, [], true, ref);
    const abortListener =
      signal &&
      addAbortListener(signal, () => {
        timeout.close();
        if (ticks === 0) wake(Promise.reject(abortError(signal)));
      });
    try {
      while (!signal?.aborted) {
        if (ticks === 0) await new Promise<void>((resolve) => (wake = resolve));
        for (; ticks > 0; ticks -= 1) yield value;
      }
      throw abortError(signal);
    } finally {
      timeout.close();
      abortListener?.[Symbol.dispose]();
    }
  }

  const virtual = {
    setTimeout(callback: Callback, delay?: unknown, ...values: unknown[]) {
      if (typeof callback !== 'function') return real.setTimeout(callback);
      return new Timeout(callback, delay, values, false);
    },
    setInterval(callback: Callback, delay?: unknown, ...values: unknown[]) {
      if (typeof callback !== 'function') return real.setInterval(callback);
      return new Timeout(callback, delay, values, true);
    },
    clearTimeout: (handle?: unknown) => stop(handle),
    clearInterval: (handle?: unknown) => stop(handle),
  };
  Object.assign(virtual.setTimeout, { [promisify.custom]: sleep });
  Object.assign(timers, virtual);
  Object.assign(globalThis, virtual);
  Object.assign(promises, { setTimeout: sleep, setInterval: intervals });
  Object.assign(Object.getPrototypeOf(promises.scheduler), {
    wait(this: unknown, delay?: unknown, options?: unknown) {
      return this === promises.scheduler
        ? sleep(delay, undefined, options)
        : Reflect.apply(real.schedulerWait, this, [delay, options]);
    },
  });
  process.getActiveResourcesInfo = () => [
    ...real.activeResources(),
    ...Array<string>(clock.referencedTimers).fill('Timeout'),
  ];

  AbortSignal.timeout = (delay) => {
    if (!Number.isInteger(delay) || delay < 0 || delay > longestSignalDelayMs) {
      return real.abortSignalTimeout.call(AbortSignal, delay);
    }
    const controller = new AbortController();
    const expire = (): void =>
      controller.abort(
        new DOMException('The operation was aborted due to timeout', 'TimeoutError'),
      );
    new Timeout(expire, delay, [], false, false);
    return controller.signal;
  };
}
