import { relative } from 'node:path';

import type { TestProject } from 'vitest/node';
import { joinObservedInputs, observeConfigCode, takeObservedInputs } from '../observe/inputs.ts';
import type { ObserverConfig } from '../observe/inputs.ts';
import type {
  BaselineCommand,
  BaselineOutcome,
  BaselineReply,
  BatchMutantResult,
  CompletedBaseline,
  EvidenceBatchCommand,
  EvidenceBatchReply,
  EvidenceCommand,
  EvidenceOutcome,
  EvidenceReply,
  ObservedInputs,
  ProcessState,
  TestId,
  VisitCommand,
  VisitReply,
  VisitTrialReply,
} from '../protocol.ts';
import { combine, reachNothing } from '../run/baseline.ts';
import { applyBinary } from '../run/reach.ts';
import type { BaselineSwitch } from '../run/switch.ts';
import { loadVitest, StockInstance } from './instance.ts';
import type { FileRun, RunLimits } from './instance.ts';
import { stockPathPlugins } from './plugin/plugin.ts';
import type { RunPlan } from './run/plan.ts';
import { onErrorOutput, StepOverrun } from './step-overrun.ts';

export type LaneTestFile = string | { readonly path: string; readonly project?: string | undefined };

export interface LaneFiles {
  readonly root: string;
  readonly testFiles: ReadonlyMap<number, LaneTestFile>;
  readonly instrumentedSource: string;
  readonly cacheDirectory: string;
  readonly firstBaselineLimits?: RunLimits;
}

interface Cost {
  readonly cpuMs: number;
  readonly loadMs: number;
  readonly wallMs: number;
}

const loadGraceMs = 20_000;
const defaultFirstBaselineLimits: RunLimits = { loadMs: 30_000, testsMs: 120_000 };

const noCost: Cost = { cpuMs: 0, loadMs: 0, wallMs: 0 };
const clean: ProcessState = { kind: 'clean' };
const stuck: ProcessState = { kind: 'dirty', reasons: ['vitest did not end a stopped run'] };
const nothing: CompletedBaseline = {
  kind: 'completed',
  tests: [],
  outsideTests: reachNothing,
  concurrentGroups: [],
  fileErrors: [],
};

const cpuTimeOf = (run: FileRun, laneMs: number): number => {
  if (run.kind !== 'reported') return laneMs;
  const { processor } = run.report;
  if (processor.kind === 'unknown') return Math.max(laneMs, run.wallMs);
  return laneMs + (processor.processId === process.pid ? 0 : processor.cpuMs);
};

const addCost = (cost: Cost, run: FileRun, laneCpu: NodeJS.CpuUsage): Cost => {
  const laneMs = (laneCpu.user + laneCpu.system) / 1000;
  return {
    cpuMs: cost.cpuMs + cpuTimeOf(run, laneMs),
    loadMs: cost.loadMs + (run.kind === 'reported' ? run.loadMs : 0),
    wallMs: cost.wallMs + run.wallMs,
  };
};

const processorUse = ({ cpuMs, loadMs, wallMs }: Cost) => ({
  cpuMs,
  idleMs: Math.max(0, wallMs - loadMs - cpuMs),
  loadMs,
  wallMs,
});

const joined = (left: CompletedBaseline, right: CompletedBaseline): CompletedBaseline => ({
  kind: 'completed',
  tests: [...left.tests, ...right.tests],
  outsideTests: combine(left.outsideTests, right.outsideTests),
  concurrentGroups: [...left.concurrentGroups, ...right.concurrentGroups],
  fileErrors: [...left.fileErrors, ...right.fileErrors],
});

const globalSetupSwitch = (): BaselineSwitch => {
  const sw: BaselineSwitch = {
    record: true,
    active: 0,
    steps: 0,
    budget: Number.POSITIVE_INFINITY,
    evaluations: 0,
    timers: 0,
    overBudget: () => {
      throw new Error('globalSetup has no step budget');
    },
    reach: () => {
      sw.evaluations += 1;
    },
    binary: (operator, left, right) => {
      sw.evaluations += 1;
      return applyBinary(operator, left, right);
    },
    truth: (value) => {
      sw.evaluations += 1;
      return value;
    },
    defer: () => {
      sw.evaluations += 1;
    },
    observe: () => {
      sw.evaluations += 1;
    },
    evalBinary: (operator, left, right) => {
      sw.evaluations += 1;
      return applyBinary(operator, left, right);
    },
    evalTruth: (value) => {
      sw.evaluations += 1;
      return value;
    },
    literal: (target) => target,
    spread: (...sources) => Object.assign({}, ...sources) as Record<PropertyKey, unknown>,
  };
  return sw;
};

const reachesMutantsInGlobalSetup = (): boolean => {
  const { __tsmutant: mutantSwitch } = globalThis as { __tsmutant?: BaselineSwitch };
  return mutantSwitch !== undefined && mutantSwitch.evaluations > 0;
};

const messageOf = (error: unknown): string =>
  error instanceof Error ? `${error.name}: ${error.message}` : String(error);

const readsOnlyViteVariables = ({ vite }: TestProject): boolean =>
  [vite.config.envPrefix ?? 'VITE_'].flat().every((prefix) => prefix.startsWith('VITE_'));

const inputsOfConfig = (root: string, project: TestProject): ObservedInputs => ({
  ...joinObservedInputs(),
  envAll: !readsOnlyViteVariables(project),
  fsReads: [project.vitest.vite, project.vite]
    .flatMap(({ config }) => config.configFileDependencies)
    .map((path) => relative(root, path)),
});

const joinedInputs = (
  left: ObservedInputs | undefined,
  right: ObservedInputs | undefined,
): ObservedInputs | undefined => left && right && joinObservedInputs(left, right);

type Attempt<Outcome> = {
  readonly outcome: Outcome;
  readonly observed?: ObservedInputs | undefined;
  readonly cost: Cost;
  readonly process: ProcessState;
};

export class StockLane {
  readonly #files: LaneFiles;
  #overrun: StepOverrun | undefined;
  #observation: Promise<void> | undefined;
  #current: StockInstance | undefined;

  constructor(files: LaneFiles) {
    this.#files = files;
    onErrorOutput((output) => this.#overrun?.read(output));
  }

  async open(): Promise<StockInstance> {
    if (this.#current !== undefined) return this.#current;
    const { root, instrumentedSource, cacheDirectory } = this.#files;
    this.#observation ??= loadVitest(root).then(() => observeConfigCode(root));
    await this.#observation;
    Object.assign(globalThis, { __tsmutant: globalSetupSwitch() });
    const plugins = stockPathPlugins({
      root,
      instrumentedSource,
      cacheDirectory,
    });
    const instance = await StockInstance.open(root, plugins);
    this.#current = instance;
    return instance;
  }

  async baseline({ request, file }: BaselineCommand): Promise<BaselineReply> {
    const { outcome, observed, cost, process } = await this.#attempt<BaselineOutcome>(() =>
      this.#measure(this.#target(file)),
    );
    return { kind: 'baseline', request, outcome, ...processorUse(cost), process, observed };
  }

  async evidence(command: EvidenceCommand): Promise<EvidenceReply> {
    let steps = 0;
    const { outcome, observed, cost, process } = await this.#attempt<EvidenceOutcome>(async () => {
      const result = await this.#judge(this.#target(command.file), command);
      steps = result.steps;
      return result;
    });
    const { request } = command;
    return {
      kind: 'evidence',
      request,
      outcome,
      steps,
      timers: 0,
      ...processorUse(cost),
      process,
      observed,
    };
  }

  async evidenceBatch(command: EvidenceBatchCommand): Promise<EvidenceBatchReply> {
    const unrun = (): readonly BatchMutantResult[] =>
      command.mutants.map(({ mutant }) => ({ mutant, outcome: null, steps: 0 }));
    try {
      const { results, observed, cost, process } = await this.#judgeBatch(
        this.#target(command.file),
        command,
      );
      return {
        kind: 'evidence-batch',
        request: command.request,
        results,
        ...processorUse(cost),
        process,
        observed,
      };
    } catch {
      await this.close();
      return {
        kind: 'evidence-batch',
        request: command.request,
        results: unrun(),
        ...processorUse(noCost),
        process: clean,
      };
    }
  }

  async visit(command: VisitCommand): Promise<VisitReply> {
    const fallbackTrials = (reason: 'no-fork' | 'crashed'): VisitTrialReply[] =>
      command.trials.map(({ mutant }) => ({
        mutant,
        outcome: { kind: 'needs-separate-load', reason },
        steps: 0,
        wallMs: 0,
      }));
    const started = performance.now();
    const attemptCpu = process.cpuUsage();
    try {
      const target = this.#target(command.file);
      const instance = await this.open();
      const projects = this.#projectsFor(instance, target);
      if (projects.length !== 1) {
        return {
          kind: 'visit',
          request: command.request,
          trials: fallbackTrials('no-fork'),
          ...processorUse(noCost),
          process: clean,
        };
      }
      const [project] = projects;
      const overrun = new StepOverrun();
      this.#overrun = overrun;
      const plan: RunPlan = {
        kind: 'visit',
        knownFailing: command.knownFailing,
        trials: command.trials,
        overrunSignal: overrun.signal,
        earlierTests: [],
        isLastProject: true,
        observer: this.#observerOf(project!),
      };
      const sumLimits = command.trials.reduce((sum, trial) => sum + trial.wallClockLimitMs, 0);
      const totalLimitMs = Math.max(30_000, sumLimits * 2 + loadGraceMs);
      const laneCpu = process.cpuUsage();
      const run = await instance.run(project!, target.path, plan, {
        loadMs: totalLimitMs,
        testsMs: totalLimitMs,
      });
      const cost = addCost(noCost, run, process.cpuUsage(laneCpu));
      if (run.kind === 'reported' && run.report.kind === 'visit') {
        const reported = new Map(run.report.trials.map((trial) => [trial.mutant, trial]));
        const trials = command.trials.map(
          ({ mutant }): VisitTrialReply =>
            reported.get(mutant) ?? {
              mutant,
              outcome: { kind: 'needs-separate-load', reason: 'crashed' },
              steps: 0,
              wallMs: 0,
            },
        );
        return {
          kind: 'visit',
          request: command.request,
          trials,
          ...processorUse(cost),
          process: clean,
          observed: this.#inputsOf(project!, run),
        };
      }
      const processState = run.kind === 'stopped' && run.vitest === 'stuck' ? stuck : clean;
      return {
        kind: 'visit',
        request: command.request,
        trials: fallbackTrials('crashed'),
        ...processorUse(cost),
        process: processState,
      };
    } catch {
      await this.close();
      const usage = process.cpuUsage(attemptCpu);
      const cost: Cost = {
        cpuMs: (usage.user + usage.system) / 1000,
        loadMs: 0,
        wallMs: performance.now() - started,
      };
      return {
        kind: 'visit',
        request: command.request,
        trials: fallbackTrials('crashed'),
        ...processorUse(cost),
        process: clean,
      };
    }
  }

  async #attempt<Outcome>(
    work: () => Promise<Attempt<Outcome>>,
  ): Promise<Attempt<Outcome | { readonly kind: 'unsupported'; readonly reason: string }>> {
    try {
      return await work();
    } catch (error) {
      await this.close();
      const outcome = { kind: 'unsupported', reason: messageOf(error) } as const;
      return { outcome, cost: noCost, process: clean };
    }
  }

  async #measure(target: { readonly path: string; readonly project?: string | undefined }): Promise<Attempt<BaselineOutcome>> {
    const instance = await this.open();
    const limits = this.#files.firstBaselineLimits ?? defaultFirstBaselineLimits;
    let cost = noCost;
    let outcome = nothing;
    let observed: ObservedInputs | undefined = joinObservedInputs();
    const earlierTests: TestId[] = [];
    const projects = this.#projectsFor(instance, target);
    for (const [index, project] of projects.entries()) {
      const isLastProject = index === projects.length - 1;
      const plan: RunPlan = {
        kind: 'baseline',
        earlierTests,
        isLastProject,
        observer: this.#observerOf(project),
      };
      const laneCpu = process.cpuUsage();
      const first = await instance.run(project, target.path, plan, limits);
      const isBlocked = first.kind === 'stopped' && first.vitest === 'usable';
      const run = isBlocked ? await instance.run(project, target.path, plan, undefined) : first;
      cost = addCost(cost, run, process.cpuUsage(laneCpu));
      observed = joinedInputs(observed, this.#inputsOf(project, run));
      if (run.kind === 'stopped') {
        const { loadMs, testsMs } = limits;
        const reason = `no end in ${loadMs} ms of load and ${testsMs} ms of tests, and vitest did not stop the run`;
        return { outcome: { kind: 'unsupported', reason }, cost, process: stuck };
      }
      if (run.kind === 'lost') {
        return { outcome: { ...outcome, fileErrors: [run.message] }, cost, process: clean };
      }
      if (run.report.kind !== 'baseline') throw new Error('The report is not of a baseline run');
      const { tests } = run.report;
      const fileErrors = run.unhandledErrors.map((message) => `Unhandled error: ${message}`);
      outcome = joined(joined(outcome, run.report.outcome), { ...nothing, fileErrors });
      earlierTests.push(...tests);
    }
    if (reachesMutantsInGlobalSetup()) {
      const reason = 'a globalSetup file reaches mutants, and it runs one time for all mutants';
      return { outcome: { kind: 'unsupported', reason }, observed, cost, process: clean };
    }
    return { outcome, observed, cost, process: clean };
  }

  async #judge(
    target: { readonly path: string; readonly project?: string | undefined },
    { mutant, selection, knownFailing, stepBudget, wallClockLimitMs }: EvidenceCommand,
  ): Promise<Attempt<EvidenceOutcome> & { readonly steps: number }> {
    const instance = await this.open();
    const overrun = new StepOverrun();
    this.#overrun = overrun;
    let cost = noCost;
    let steps = 0;
    let observed: ObservedInputs | undefined = joinObservedInputs();
    const earlierTests: TestId[] = [];
    const projects = this.#projectsFor(instance, target);
    for (const [index, project] of projects.entries()) {
      const plan: RunPlan = {
        kind: 'evidence',
        mutant: mutant ?? 0,
        selection,
        knownFailing,
        stepBudget,
        overrunSignal: overrun.signal,
        earlierTests,
        isLastProject: index === projects.length - 1,
        observer: this.#observerOf(project),
      };
      const attempt = async (): Promise<FileRun> => {
        const laneCpu = process.cpuUsage();
        const limitMs = Math.max(1, wallClockLimitMs - cost.wallMs);
        const limits = { loadMs: limitMs + loadGraceMs, testsMs: limitMs };
        const run = await instance.run(project, target.path, plan, limits);
        cost = addCost(cost, run, process.cpuUsage(laneCpu));
        return run;
      };
      const first = await attempt();
      const run = first.kind === 'lost' ? await attempt() : first;
      observed = joinedInputs(observed, this.#inputsOf(project, run));
      const end = (outcome: EvidenceOutcome, state = clean) => ({
        outcome,
        observed,
        cost,
        steps,
        process: state,
      });
      if (run.kind === 'stopped') {
        const limit = overrun.isSeen ? 'steps' : 'wall-clock';
        const outcome = { kind: 'over-budget', limit } as const;
        return end(outcome, run.vitest === 'stuck' ? stuck : clean);
      }
      if (run.kind === 'lost') return end({ kind: 'failed', test: null, message: run.message });
      if (run.report.kind !== 'evidence') throw new Error('The report is not of an evidence run');
      const { outcome, tests } = run.report;
      steps += run.report.steps;
      if (outcome.kind !== 'passed') return end(outcome);
      const [unhandled] = run.unhandledErrors;
      if (unhandled?.startsWith('StepBudgetExceeded: ')) {
        return end({ kind: 'over-budget', limit: 'steps' });
      }
      if (unhandled !== undefined) {
        return end({ kind: 'failed', test: null, message: `Unhandled error: ${unhandled}` });
      }
      earlierTests.push(...tests);
    }
    return { outcome: { kind: 'passed' }, observed, cost, steps, process: clean };
  }

  async #judgeBatch(
    target: { readonly path: string; readonly project?: string | undefined },
    { mutants, wallClockLimitMs }: EvidenceBatchCommand,
  ): Promise<{
    readonly results: readonly BatchMutantResult[];
    readonly observed?: ObservedInputs | undefined;
    readonly cost: Cost;
    readonly process: ProcessState;
  }> {
    const unrun = (): readonly BatchMutantResult[] =>
      mutants.map(({ mutant }) => ({ mutant, outcome: null, steps: 0 }));
    const instance = await this.open();
    const projects = this.#projectsFor(instance, target);
    if (projects.length !== 1) return { results: unrun(), cost: noCost, process: clean };
    const [project] = projects;
    const overrun = new StepOverrun();
    this.#overrun = overrun;
    const plan: RunPlan = {
      kind: 'evidence-batch',
      mutants,
      overrunSignal: overrun.signal,
      earlierTests: [],
      isLastProject: true,
      observer: this.#observerOf(project!),
    };
    const laneCpu = process.cpuUsage();
    const limits = { loadMs: wallClockLimitMs + loadGraceMs, testsMs: wallClockLimitMs };
    const run = await instance.run(project!, target.path, plan, limits);
    const cost = addCost(noCost, run, process.cpuUsage(laneCpu));
    if (run.kind === 'stopped') {
      return { results: unrun(), cost, process: run.vitest === 'stuck' ? stuck : clean };
    }
    if (run.kind === 'lost' || run.unhandledErrors.length > 0) {
      return { results: unrun(), cost, process: clean };
    }
    if (run.report.kind !== 'evidence-batch') {
      throw new Error('The report is not of a batch evidence run');
    }
    const { results } = run.report;
    return { results, observed: this.#inputsOf(project!, run), cost, process: clean };
  }

  async close(): Promise<void> {
    const current = this.#current;
    this.#current = undefined;
    await current?.close();
  }

  #inputsOf(project: TestProject, run: FileRun): ObservedInputs | undefined {
    if (run.kind !== 'reported') return undefined;
    const ofConfig = inputsOfConfig(this.#files.root, project);
    return joinObservedInputs(run.report.observed, takeObservedInputs(), ofConfig);
  }

  #observerOf(project: TestProject): ObserverConfig {
    const { root, instrumentedSource, cacheDirectory } = this.#files;
    return {
      projectRoot: root,
      ignoredDirs: [instrumentedSource, cacheDirectory, project.tmpDir],
    };
  }

  #target(file: number): { readonly path: string; readonly project?: string | undefined } {
    const entry = this.#files.testFiles.get(file);
    if (entry === undefined) throw new Error(`The build has no test file ${file}`);
    return typeof entry === 'string' ? { path: entry } : entry;
  }

  #projectsFor(
    instance: StockInstance,
    target: { readonly path: string; readonly project?: string | undefined },
  ): readonly TestProject[] {
    return target.project !== undefined
      ? [instance.projectOf(target.path, target.project)]
      : instance.projectsOf(target.path);
  }
}
