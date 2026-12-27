import type { Test } from '@vitest/runner';

import type { BuildKind, Manifest, ModuleEntry } from './build/manifest.ts';
import { ExternalModules } from './modules/externals.ts';
import { ModuleGraph } from './modules/graph.ts';
import type {
  BaselineCommand,
  BaselineOutcome,
  BaselineReply,
  EvidenceCommand,
  EvidenceOutcome,
  EvidenceReply,
  TestId,
} from './protocol.ts';
import {
  nextEventLoopTurn,
  now,
  startProcessorMeasurement,
  startTimer,
  stopTimer,
} from './realm/clock.ts';
import { installVirtualClockReads, noteClockReads } from './realm/clock-reads.ts';
import { installDefines } from './realm/defines.ts';
import { RealmGuard, settleLazyGlobals } from './realm/fingerprint.ts';
import { trackPendingWork } from './realm/pending-work.ts';
import { installVirtualTimers, trackImmediates } from './realm/timers.ts';
import { VirtualClock } from './realm/virtual-clock.ts';
import { BaselineMeasurement } from './run/baseline.ts';
import { withCleanInstance } from './run/clean-instance.ts';
import type { CleanInstance, RunSurroundings } from './run/clean-instance.ts';
import { FirstFailure, missingTests } from './run/evidence.ts';
import { errorMessage } from './run/life-cycle.ts';
import { ReachRecorder } from './run/reach.ts';
import { skipUnselected } from './run/spec-file.ts';
import { baselineSwitch, evidenceSwitch } from './run/switch.ts';
import type { ProjectSettings } from './settings/project-settings.ts';
import { environmentRefusal } from './vitest/environment.ts';
import { loadProjectVitest } from './vitest/project-vitest.ts';
import { SpecSession, UnsupportedFeature } from './vitest/session.ts';
import { createSpecApi } from './vitest/spec-api.ts';

const clean = { kind: 'clean' } as const;

async function openSurroundings(root: string, settings: ProjectSettings): Promise<RunSurroundings> {
  const pendingWork = trackPendingWork();
  const clock = new VirtualClock(pendingWork);
  installVirtualClockReads(clock);
  installVirtualTimers(clock, pendingWork.timerStarted);
  const vitest = await loadProjectVitest(root, settings);
  noteClockReads(clock, vitest.index.vi);
  const session = new SpecSession();
  const specApi = createSpecApi(vitest, session);
  if (settings.globals) specApi.registerGlobals();
  installDefines(settings);
  const immediates = trackImmediates();
  settleLazyGlobals();
  const realm = new RealmGuard();
  return { settings, vitest, session, specApi, clock, immediates, pendingWork, realm };
}

export class Harness {
  readonly #manifest: Manifest;
  readonly #settings: ProjectSettings;
  readonly #graphs: Readonly<Record<BuildKind, ModuleGraph>>;
  readonly #recorder: ReachRecorder;
  #surroundings: Promise<RunSurroundings> | undefined;

  constructor(manifest: Manifest, settings: ProjectSettings) {
    const externals = new ExternalModules();
    this.#manifest = manifest;
    this.#settings = settings;
    this.#recorder = new ReachRecorder(manifest.highestMutant);
    this.#graphs = {
      baseline: new ModuleGraph(manifest.modules, 'baseline', externals),
      mutant: new ModuleGraph(manifest.modules, 'mutant', externals),
    };
  }

  surroundings(): Promise<RunSurroundings> {
    this.#surroundings ??= openSurroundings(this.#manifest.root, this.#settings);
    return this.#surroundings;
  }

  async baseline({ request, file }: BaselineCommand): Promise<BaselineReply> {
    const spec = this.#testFile(file);
    const reply = { kind: 'baseline', request } as const;
    const reason = this.#unsupportedReason(spec);
    if (reason !== undefined) {
      const outcome = { kind: 'unsupported', reason } as const;
      return { ...reply, outcome, cpuMs: 0, idleMs: 0, loadMs: 0, wallMs: 0, process: clean };
    }
    const surroundings = await this.surroundings();
    const { session, pendingWork, clock } = surroundings;
    await this.#prepare(this.#graphs.baseline, spec, surroundings);

    const processorUse = startProcessorMeasurement();
    const started = now();
    let loadMs = 0;
    this.#recorder.take();
    const mutantSwitch = baselineSwitch(this.#recorder);
    pendingWork.onTimerStart(() => {
      mutantSwitch.timers += 1;
    });
    const observer = new BaselineMeasurement(this.#recorder, mutantSwitch, clock);
    const work = async (instance: CleanInstance): Promise<BaselineOutcome> => {
      const collected = await this.#collect(instance);
      loadMs = now() - started;
      if (collected === undefined) return this.#unsupported(session);
      if (collected.loadErrors.length > 0) collected.loadErrors.forEach(observer.suiteFailed);
      else await instance.runTests(collected);
      await nextEventLoopTurn();
      if (session.hasUnhandledError) {
        observer.suiteFailed(`Unhandled error: ${errorMessage(session.unhandledError)}`);
      }
      return session.unsupportedReason === undefined
        ? observer.outcome(collected.tests)
        : this.#unsupported(session);
    };
    const { result: outcome, process } = await withCleanInstance(
      surroundings,
      { specPath: spec.id, graph: this.#graphs.baseline, mutantSwitch, observer, whenStuck() {} },
      work,
    );
    const wallMs = clock.now() - started;
    return { ...reply, outcome, ...processorUse(), loadMs, wallMs, process };
  }

  async evidence(command: EvidenceCommand): Promise<EvidenceReply> {
    const { request, mutant, selection, stepBudget, timerBudget, wallClockLimitMs } = command;
    const spec = this.#testFile(command.file);
    if (mutant !== null && mutant > this.#manifest.highestMutant) {
      throw new Error(`The build has no mutant ${mutant}`);
    }
    const reply = { kind: 'evidence', request } as const;
    const reason = this.#unsupportedReason(spec);
    if (reason !== undefined) {
      const outcome = { kind: 'unsupported', reason } as const;
      return { ...reply, outcome, steps: 0, timers: 0, cpuMs: 0, idleMs: 0, loadMs: 0, wallMs: 0, process: clean };
    }
    const surroundings = await this.surroundings();
    const { session, pendingWork } = surroundings;
    await this.#prepare(this.#graphs.mutant, spec, surroundings);

    const processorUse = startProcessorMeasurement();
    const started = now();
    let loadMs = 0;
    let isOverSteps = false;
    const mutantSwitch = evidenceSwitch(mutant ?? 0, stepBudget.outsideTests, () => {
      isOverSteps = true;
    });
    const interruption = Promise.withResolvers<EvidenceOutcome>();
    const isOverWallClock = (): boolean => now() - started >= wallClockLimitMs;
    let timers = 0;
    let allowedTimers = timerBudget.outsideTests;
    let testIds: ReadonlyMap<Test, TestId> = new Map();
    pendingWork.onTimerStart(() => {
      timers += 1;
      if (timers > allowedTimers) interruption.resolve({ kind: 'over-budget', limit: 'timers' });
    });
    const knownFailing = new Set(command.knownFailing);
    const observer = new FirstFailure(
      () => isOverSteps || session.hasUnhandledError || isOverWallClock(),
      (test) => knownFailing.has(testIds.get(test)!),
      (test) => {
        const id = testIds.get(test)!;
        mutantSwitch.budget += stepBudget.tests[id] ?? 0;
        allowedTimers += timerBudget.tests[id] ?? 0;
      },
    );
    const work = async (instance: CleanInstance): Promise<EvidenceOutcome> => {
      const collected = await this.#collect(instance);
      loadMs = now() - started;
      if (collected === undefined) return this.#unsupported(session);
      const [loadError] = collected.loadErrors;
      if (loadError !== undefined) return { kind: 'failed', test: null, message: loadError };
      const missing = missingTests(command, collected.tests);
      if (missing.length > 0) return { kind: 'missing-tests', tests: missing };
      if (selection.kind === 'tests') {
        const selected = new Set(selection.tests.map((id) => collected.tests.get(id)!));
        skipUnselected(collected.file, selected);
      }
      testIds = new Map([...collected.tests].map(([id, test]) => [test, id]));
      await instance.runTests(collected);
      await nextEventLoopTurn();
      const outcome = observer.outcome(collected.tests);
      return outcome.kind === 'passed' && session.hasUnhandledError
        ? {
            kind: 'failed',
            test: null,
            message: `Unhandled error: ${errorMessage(session.unhandledError)}`,
          }
        : outcome;
    };

    const timer = startTimer(
      () => interruption.resolve({ kind: 'over-budget', limit: 'wall-clock' }),
      wallClockLimitMs,
    );
    const { result, process } = await withCleanInstance(
      surroundings,
      {
        specPath: spec.id,
        graph: this.#graphs.mutant,
        mutantSwitch,
        observer,
        whenStuck: () => interruption.resolve({ kind: 'over-budget', limit: 'no-progress' }),
      },
      (instance) => Promise.race([work(instance), interruption.promise]),
    );
    stopTimer(timer);
    const outcome = ((): EvidenceOutcome => {
      if (session.unsupportedReason !== undefined) return this.#unsupported(session);
      if (isOverSteps) return { kind: 'over-budget', limit: 'steps' };
      if (isOverWallClock()) return { kind: 'over-budget', limit: 'wall-clock' };
      return result;
    })();
    const { steps } = mutantSwitch;
    return { ...reply, outcome, steps, timers, ...processorUse(), loadMs, wallMs: now() - started, process };
  }

  async #prepare(
    graph: ModuleGraph,
    spec: ModuleEntry,
    { realm }: RunSurroundings,
  ): Promise<void> {
    for (const id of [...this.#settings.setupFiles, spec.id]) {
      if (await graph.prepare(id)) realm.expectChanges();
    }
  }

  async #collect(
    instance: CleanInstance,
  ): Promise<Awaited<ReturnType<CleanInstance['collect']>> | undefined> {
    try {
      return await instance.collect();
    } catch (error) {
      if (error instanceof UnsupportedFeature) return undefined;
      throw error;
    }
  }

  #unsupported(session: SpecSession): { readonly kind: 'unsupported'; readonly reason: string } {
    return { kind: 'unsupported', reason: session.unsupportedReason ?? 'an unknown feature' };
  }

  #testFile(file: number): ModuleEntry {
    const entry = this.#manifest.testFiles.get(file);
    if (entry === undefined) throw new Error(`The build has no test file ${file}`);
    return entry;
  }

  #unsupportedReason({ id }: ModuleEntry): string | undefined {
    return this.#settings.unsupported[0] ?? environmentRefusal(id, this.#settings.environment);
  }
}
