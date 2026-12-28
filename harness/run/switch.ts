import {
  observeLiteral,
  patchCopyBuiltins,
  spreadObserved,
  type FieldMutant,
  type ObservationHost,
} from '../observe/carriers.ts';
import type { MutantId } from '../protocol.ts';
import { applyBinary, type ReachRecorder, type Shadow } from './reach.ts';

export class StepBudgetExceeded extends Error {
  override name = 'StepBudgetExceeded';
}

type RecordHelpers = Pick<ReachRecorder, 'reach' | 'binary' | 'truth' | 'defer' | 'observe'>;

export interface MutantSwitch extends Partial<RecordHelpers> {
  record: boolean;
  active: MutantId | 0;
  steps: number;
  budget: number;
  readonly overBudget: () => never;
  readonly evalBinary: (
    operator: string,
    left: unknown,
    right: unknown,
    ...shadows: Shadow[]
  ) => unknown;
  readonly evalTruth: (value: unknown, ...constants: Shadow[]) => unknown;
  readonly literal: <T extends Record<PropertyKey, unknown>>(
    target: T,
    fields: readonly FieldMutant[],
    wholeIds?: readonly MutantId[],
  ) => T;
  readonly spread: (...sources: readonly unknown[]) => Record<PropertyKey, unknown>;
}

export interface BaselineSwitch extends MutantSwitch {
  evaluations: number;
  timers: number;
  moduleStarted?: () => void;
  moduleEnded?: () => void;
}

const noop = (): void => {};

class BaselineSwitchState implements BaselineSwitch {
  record = true;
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
  readonly defer: RecordHelpers['defer'];
  readonly observe: RecordHelpers['observe'];
  readonly #host: ObservationHost;

  constructor({ reach, binary, truth, defer, observe }: RecordHelpers) {
    patchCopyBuiltins();
    this.#reach = reach;
    this.binary = binary;
    this.truth = truth;
    this.defer = defer;
    this.observe = observe;
    const self = this;
    this.#host = {
      get record() {
        return self.record;
      },
      get active() {
        return self.active;
      },
      defer,
      observe,
    };
  }

  overBudget(): never {
    throw new Error('A baseline run has no step budget');
  }

  reach(...ids: MutantId[]): void {
    this.evaluations += ids.length;
    this.#reach(...ids);
  }

  evalBinary(
    operator: string,
    left: unknown,
    right: unknown,
    ...shadows: Shadow[]
  ): unknown {
    return this.record
      ? this.binary(operator, left, right, ...shadows)
      : applyBinary(operator, left, right);
  }

  evalTruth(value: unknown, ...constants: Shadow[]): unknown {
    return this.record ? this.truth(value, ...constants) : value;
  }

  literal<T extends Record<PropertyKey, unknown>>(
    target: T,
    fields: readonly FieldMutant[],
    wholeIds: readonly MutantId[] = [],
  ): T {
    return observeLiteral(target, fields, wholeIds, this.#host);
  }

  spread(...sources: readonly unknown[]): Record<PropertyKey, unknown> {
    return spreadObserved(this.#host, ...sources);
  }
}

class EvidenceSwitch implements MutantSwitch {
  record = false;
  active: MutantId | 0;
  readonly #onOverBudget: () => void;
  steps = 0;
  budget: number;
  readonly #host: ObservationHost;

  constructor(active: MutantId | 0, budget: number, onOverBudget: () => void) {
    patchCopyBuiltins();
    this.active = active;
    this.budget = budget;
    this.#onOverBudget = onOverBudget;
    const self = this;
    this.#host = {
      get record() {
        return self.record;
      },
      get active() {
        return self.active;
      },
      defer: noop,
      observe: noop,
    };
  }

  overBudget(): never {
    this.#onOverBudget();
    throw new StepBudgetExceeded(`The run used more than ${this.budget} steps`);
  }

  evalBinary(operator: string, left: unknown, right: unknown): unknown {
    return applyBinary(operator, left, right);
  }

  evalTruth(value: unknown): unknown {
    return value;
  }

  literal<T extends Record<PropertyKey, unknown>>(
    target: T,
    fields: readonly FieldMutant[],
    wholeIds: readonly MutantId[] = [],
  ): T {
    return observeLiteral(target, fields, wholeIds, this.#host);
  }

  spread(...sources: readonly unknown[]): Record<PropertyKey, unknown> {
    return spreadObserved(this.#host, ...sources);
  }
}

export const baselineSwitch = (helpers: RecordHelpers): BaselineSwitch =>
  new BaselineSwitchState(helpers);

export const evidenceSwitch = (
  active: MutantId | 0,
  budget: number,
  onOverBudget: () => void,
): MutantSwitch => new EvidenceSwitch(active, budget, onOverBudget);
