export type ProcessorTime =
  | { readonly kind: 'measured'; readonly processId: number; readonly cpuMs: number }
  | { readonly kind: 'unknown' };

export interface TestHost {
  readonly writeErrorNow: (text: string) => void;
  readonly startProcessorMeter: () => () => ProcessorTime;
  readonly shareChangedBuiltins: () => void;
  readonly hasClocksWithoutNotes: () => boolean;
}

const node = (): TestHost => {
  const { stderr } = process;
  const write = stderr.write.bind(stderr);
  return {
    writeErrorNow: (text) => void write(`${text}\n`),
    startProcessorMeter() {
      const before = process.cpuUsage();
      return () => {
        const { user, system } = process.cpuUsage(before);
        return { kind: 'measured', processId: process.pid, cpuMs: (user + system) / 1000 };
      };
    },
    shareChangedBuiltins: () => process.getBuiltinModule('node:module').syncBuiltinESMExports(),
    hasClocksWithoutNotes: () => false,
  };
};

interface LoadedModule {
  readonly meta?: { readonly externalize?: string };
}

interface WorkerdGlobals {
  readonly __console: Pick<Console, 'error'>;
  readonly __vitest_worker__: {
    readonly evaluatedModules: { readonly idToModuleMap: ReadonlyMap<string, LoadedModule> };
  };
}

const snapshotModuleOfThePool = 'cloudflare:snapshot';

const workerd = (): TestHost => {
  const { __console: console, __vitest_worker__: worker } =
    globalThis as unknown as WorkerdGlobals;
  const write = console.error.bind(console);
  return {
    writeErrorNow: write,
    startProcessorMeter: () => () => ({ kind: 'unknown' }),
    shareChangedBuiltins: () => {},
    hasClocksWithoutNotes: () =>
      [...worker.evaluatedModules.idToModuleMap.values()].some(({ meta }) => {
        const external = meta?.externalize;
        return (
          external !== undefined &&
          external !== snapshotModuleOfThePool &&
          !/^(?:\/|file:)/.test(external)
        );
      }),
  };
};

export const testHost: TestHost = 'WebSocketPair' in globalThis ? workerd() : node();
