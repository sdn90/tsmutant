import { AsyncResource, createHook } from 'node:async_hooks';

import { isHarnessStart, isHarnessTurnPending } from './clock.ts';

export interface PendingWork {
  readonly canContinue: () => boolean;
  readonly hasHiddenWork: () => boolean;
  readonly timerStarted: () => void;
  readonly onTimerStart: (listener: () => void) => void;
}

const webAssembly = Reflect.get(globalThis, 'WebAssembly') as object;
const webAssemblyStarts = ['compile', 'compileStreaming', 'instantiate', 'instantiateStreaming'];

function replaceFunction(
  owner: object,
  name: string,
  replacementOf: (original: Function) => Function,
): void {
  const original: unknown = Reflect.get(owner, name);
  if (typeof original !== 'function') return;
  const replacement = replacementOf(original);
  Object.defineProperties(replacement, Object.getOwnPropertyDescriptors(original));
  Reflect.set(owner, name, replacement);
}

export function trackPendingWork(): PendingWork {
  const resources = new Set<number>();
  let hiddenWorks = 0;
  let onTimerStart = (): void => {};
  const timerStarted = (): void => onTimerStart();

  createHook({
    trackPromises: false,
    init(id, type, _trigger, resource) {
      if (type === 'PROMISE' || resource instanceof AsyncResource || isHarnessStart()) return;
      resources.add(id);
      if (type === 'Timeout') timerStarted();
    },
    destroy(id) {
      resources.delete(id);
    },
  }).enable();

  const trackHidden = <Value>(work: Promise<Value>): Promise<Value> => {
    hiddenWorks += 1;
    return work.finally(() => {
      hiddenWorks -= 1;
    });
  };
  for (const name of webAssemblyStarts) {
    replaceFunction(
      webAssembly,
      name,
      (start) =>
        (...values: unknown[]) =>
          trackHidden(Reflect.apply(start, webAssembly, values)),
    );
  }
  replaceFunction(Atomics, 'waitAsync', (start) => (...values: unknown[]) => {
    const wait = Reflect.apply(start, Atomics, values);
    return wait.async ? { async: true, value: trackHidden(wait.value) } : wait;
  });

  const hasHiddenWork = (): boolean => hiddenWorks > 0;
  return {
    canContinue: () => hasHiddenWork() || resources.size > 0 || isHarnessTurnPending(),
    hasHiddenWork,
    timerStarted,
    onTimerStart(listener) {
      onTimerStart = listener;
    },
  };
}
