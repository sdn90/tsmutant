import type { ProcessorUse } from '../protocol.ts';

const {
  setTimeout,
  clearTimeout: stopTimer,
  clearImmediate: stopImmediate,
  setImmediate,
} = globalThis;

export const now: () => number = performance.now.bind(performance);

export function startProcessorMeasurement(): () => ProcessorUse {
  const cpu = process.cpuUsage();
  const loop = performance.eventLoopUtilization();
  return () => {
    const { user, system } = process.cpuUsage(cpu);
    return {
      cpuMs: (user + system) / 1000,
      idleMs: performance.eventLoopUtilization(loop).idle,
    };
  };
}

export { stopImmediate, stopTimer };

let isStartedByHarness = false;
export const isHarnessStart = (): boolean => isStartedByHarness;

function startForHarness<Started>(start: () => Started): Started {
  isStartedByHarness = true;
  try {
    return start();
  } finally {
    isStartedByHarness = false;
  }
}

export const startTimer = (action: () => void, delayMs: number): NodeJS.Timeout =>
  startForHarness(() => setTimeout(action, delayMs).unref());

export const startImmediate = (action: () => void): NodeJS.Immediate =>
  startForHarness(() => setImmediate(action));

export const runMicrotasksAndTicks = Reflect.get(process, '_tickCallback') as () => void;

let pendingTurns = 0;
export const isHarnessTurnPending = (): boolean => pendingTurns > 0;

export const nextEventLoopTurn = (): Promise<void> =>
  new Promise((resolve) => {
    pendingTurns += 1;
    startImmediate(() => {
      pendingTurns -= 1;
      resolve();
    });
  });
