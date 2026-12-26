import type { MutantId } from '../protocol.ts';
import type { ReachRecorder } from './reach.ts';

export class StepBudgetExceeded extends Error {
  override name = 'StepBudgetExceeded';
}

type RecordHelpers = Pick<ReachRecorder, 'reach' | 'binary' | 'truth'>;

export interface MutantSwitch extends Partial<RecordHelpers> {
  readonly active: MutantId | 0;
  steps: number;
  budget: number;
  readonly overBudget: () => never;
}

export interface BaselineSwitch extends MutantSwitch {
  evaluations: number;
  timers: number;
  moduleStarted?: () => void;
  moduleEnded?: () => void;
}

export const baselineSwitch = ({ reach, binary, truth }: RecordHelpers): BaselineSwitch => ({
  active: 0,
  steps: 0,
  budget: Number.POSITIVE_INFINITY,
  overBudget() {
    throw new Error('A baseline run has no step budget');
  },
  evaluations: 0,
  timers: 0,
  reach(...ids) {
    this.evaluations += ids.length;
    reach(...ids);
  },
  binary,
  truth,
});

export const evidenceSwitch = (
  active: MutantId | 0,
  budget: number,
  onOverBudget: () => void,
): MutantSwitch => ({
  get active() {
    if (++this.steps > this.budget) this.overBudget();
    return active;
  },
  steps: 0,
  budget,
  overBudget() {
    onOverBudget();
    throw new StepBudgetExceeded(`The run used more than ${this.budget} steps`);
  },
});
