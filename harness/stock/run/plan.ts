import type {
  BatchMutant,
  BatchMutantResult,
  CompletedBaseline,
  CountsByTest,
  EvidenceOutcome,
  MutantId,
  TestId,
  TestSelection,
} from '../../protocol.ts';
import type { ProcessorTime } from './host.ts';

interface PlanInOneProject {
  readonly earlierTests: readonly TestId[];
  readonly isLastProject: boolean;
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

export type RunPlan = BaselinePlan | EvidencePlan | EvidenceBatchPlan;

export type RunResult =
  | { readonly kind: 'baseline'; readonly outcome: CompletedBaseline }
  | { readonly kind: 'evidence'; readonly outcome: EvidenceOutcome; readonly steps: number }
  | { readonly kind: 'evidence-batch'; readonly results: readonly BatchMutantResult[] };

export type RunReport = RunResult & {
  readonly tests: readonly TestId[];
  readonly processor: ProcessorTime;
};

declare module 'vitest' {
  interface ProvidedContext {
    tsmutantRun: RunPlan;
  }
  interface TaskMeta {
    tsmutantRun?: RunReport;
  }
}
