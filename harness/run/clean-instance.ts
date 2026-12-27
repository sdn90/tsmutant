import type { ModuleGraph } from '../modules/graph.ts';
import { ModuleInstances } from '../modules/instances.ts';
import type { ProcessState } from '../protocol.ts';
import { nextEventLoopTurn } from '../realm/clock.ts';
import type { RealmGuard } from '../realm/fingerprint.ts';
import type { PendingWork } from '../realm/pending-work.ts';
import type { RunImmediates } from '../realm/timers.ts';
import type { VirtualClock } from '../realm/virtual-clock.ts';
import type { ProjectSettings } from '../settings/project-settings.ts';
import type { ProjectVitest } from '../vitest/project-vitest.ts';
import type { SpecSession } from '../vitest/session.ts';
import type { SpecApi } from '../vitest/spec-api.ts';
import { TestSignals } from '../vitest/test-signals.ts';
import { errorMessage, LifeCycle } from './life-cycle.ts';
import type { LifeCycleObserver } from './life-cycle.ts';
import { collectSpecFile } from './spec-file.ts';
import type { SpecFile } from './spec-file.ts';
import type { MutantSwitch } from './switch.ts';

export interface RunSurroundings {
  readonly settings: ProjectSettings;
  readonly vitest: ProjectVitest;
  readonly session: SpecSession;
  readonly specApi: SpecApi;
  readonly clock: VirtualClock;
  readonly immediates: RunImmediates;
  readonly pendingWork: PendingWork;
  readonly realm: RealmGuard;
}

export interface CleanInstance {
  readonly collect: () => Promise<SpecFile>;
  readonly runTests: (spec: SpecFile) => Promise<void>;
}

interface InstanceParts {
  readonly specPath: string;
  readonly graph: ModuleGraph;
  readonly mutantSwitch: MutantSwitch;
  readonly observer: LifeCycleObserver;
  readonly whenStuck: () => void;
}

function undoVitestChanges({ vitest, clock, immediates }: RunSurroundings): string[] {
  const { vi } = vitest.index;
  const undoSteps = [
    vi.useRealTimers,
    vi.unstubAllGlobals,
    vi.unstubAllEnvs,
    vi.restoreAllMocks,
    vi.resetConfig,
    () => clock.endRun(),
    immediates.stopAll,
  ];
  return undoSteps.flatMap((undo) => {
    try {
      undo();
      return [];
    } catch (error) {
      return [errorMessage(error)];
    }
  });
}

export async function withCleanInstance<Result>(
  surroundings: RunSurroundings,
  { specPath, graph, mutantSwitch, observer, whenStuck }: InstanceParts,
  body: (instance: CleanInstance) => Promise<Result>,
): Promise<{ readonly result: Result; readonly process: ProcessState }> {
  const { vitest, session, specApi, settings, clock, immediates, pendingWork, realm } = surroundings;
  immediates.forget();
  const restoreRealm = realm.startRun();
  clock.startRun(whenStuck);
  const modules = new ModuleInstances(graph, {
    specPath,
    mutantSwitch,
    environment: vitest.importMetaEnv,
    harnessModule: specApi.harnessModule,
    unsupported: session.unsupported,
  });
  session.start(() => modules.discard());

  const signals = new TestSignals();
  const runner = vitest.createRunner((filepath, source) => {
    if (source === 'setup') modules.forgetEvaluated(filepath);
    return modules.load(filepath);
  }, signals);
  const { handlerOf } = specApi;
  const lifeCycle = new LifeCycle({
    vitest,
    settings,
    session,
    runner,
    signals,
    handlerOf,
    observer,
    clock,
  });
  const running = { count: 0 };
  const tracked = async <Value>(work: Promise<Value>): Promise<Value> => {
    running.count += 1;
    const value = await work;
    running.count -= 1;
    return value;
  };

  const result = await body({
    collect: () => tracked(collectSpecFile(vitest, session, handlerOf, runner.stock, specPath)),
    runTests: ({ file }) => tracked(lifeCycle.run(file)),
  });
  session.currentTest = undefined;
  runner.closeSnapshots();
  const reasons = [...undoVitestChanges(surroundings), ...(await restoreRealm())];
  if (running.count > 0 || lifeCycle.leftWorkRunning) {
    await nextEventLoopTurn();
    if (clock.hasTimers || pendingWork.canContinue()) reasons.push('a test is still running');
  }
  if (pendingWork.hasHiddenWork()) reasons.push('hidden native work is still pending');
  return { result, process: reasons.length > 0 ? { kind: 'dirty', reasons } : { kind: 'clean' } };
}
