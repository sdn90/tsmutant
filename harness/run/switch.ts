import type { MutantId } from '../protocol.ts';
import type { ReachRecorder } from './reach.ts';

export class StepBudgetExceeded extends Error {
  override name = 'StepBudgetExceeded';
}

type RecordHelpers = Pick<ReachRecorder, 'reach' | 'binary' | 'truth'>;

export interface MutantSwitch extends Partial<RecordHelpers> {
  active: MutantId | 0;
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

class BaselineSwitchState implements BaselineSwitch {
  active: MutantId | 0 = 0;
  steps = 0;
  budget = Number.POSITIVE_INFINITY;
  evaluations = 0;
  timers = 0;
  moduleStarted?: () => void;
  moduleEnded?: () => void;
  readonly #reach: RecordHelpers['reach'];
  readonly binary: RecordHelpers['binary'];
  readonly truth: RecordHelpers['truth'];

  constructor({ reach, binary, truth }: RecordHelpers) {
    this.#reach = reach;
    this.binary = binary;
    this.truth = truth;
  }

  overBudget(): never {
    throw new Error('A baseline run has no step budget');
  }

  reach(...ids: MutantId[]): void {
    this.evaluations += ids.length;
    this.#reach(...ids);
  }
}

class EvidenceSwitch implements MutantSwitch {
  active: MutantId | 0;
  readonly #onOverBudget: () => void;
  steps = 0;
  budget: number;

  constructor(active: MutantId | 0, budget: number, onOverBudget: () => void) {
    this.active = active;
    this.budget = budget;
    this.#onOverBudget = onOverBudget;
  }

  overBudget(): never {
    this.#onOverBudget();
    throw new StepBudgetExceeded(`The run used more than ${this.budget} steps`);
  }
}

export const baselineSwitch = (helpers: RecordHelpers): BaselineSwitch =>
  new BaselineSwitchState(helpers);

export const evidenceSwitch = (
  active: MutantId | 0,
  budget: number,
  onOverBudget: () => void,
): MutantSwitch => new EvidenceSwitch(active, budget, onOverBudget);
