import type { ObserverConfig } from '../../observe/inputs.ts';
import type {
  BatchMutant,
  BatchMutantResult,
  CompletedBaseline,
  CountsByTest,
  EvidenceOutcome,
  MutantId,
  ObservedInputs,
  TestId,
  TestSelection,
  VisitTrial,
  VisitTrialReply,
} from '../../protocol.ts';
import type { ProcessorTime } from './host.ts';

interface PlanInOneProject {
  readonly earlierTests: readonly TestId[];
  readonly isLastProject: boolean;
  readonly observer: ObserverConfig;
}

export interface BaselinePlan extends PlanInOneProject {
  readonly kind: 'baseline';
}

export interface EvidencePlan extends PlanInOneProject {
  readonly kind: 'evidence';
  readonly mutant: MutantId | 0;
  readonly selection: TestSelection;
  readonly knownFailing: readonly TestId[];
  readonly stepBudget: CountsByTest;
  readonly overrunSignal: string;
}

export interface EvidenceBatchPlan extends PlanInOneProject {
  readonly kind: 'evidence-batch';
  readonly mutants: readonly BatchMutant[];
  readonly overrunSignal: string;
}

export interface VisitPlan extends PlanInOneProject {
  readonly kind: 'visit';
  readonly knownFailing: readonly TestId[];
  readonly trials: readonly VisitTrial[];
  readonly overrunSignal: string;
}

export type RunPlan = BaselinePlan | EvidencePlan | EvidenceBatchPlan | VisitPlan;

export type RunResult =
  | { readonly kind: 'baseline'; readonly outcome: CompletedBaseline }
  | { readonly kind: 'evidence'; readonly outcome: EvidenceOutcome; readonly steps: number }
  | { readonly kind: 'evidence-batch'; readonly results: readonly BatchMutantResult[] }
  | { readonly kind: 'visit'; readonly trials: readonly VisitTrialReply[] };

export type RunReport = RunResult & {
  readonly tests: readonly TestId[];
  readonly processor: ProcessorTime;
  readonly observed: ObservedInputs;
};

declare module 'vitest' {
  interface ProvidedContext {
    tsmutantRun: RunPlan;
  }
  interface TaskMeta {
    tsmutantRun?: RunReport;
  }
}
