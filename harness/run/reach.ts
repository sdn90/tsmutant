import type { MutantId } from '../protocol.ts';

export type Shadow = MutantId | string | boolean;

const isComparable = (value: unknown): boolean =>
  typeof value === 'number' || typeof value === 'string' || typeof value === 'boolean';

export function applyBinary(operator: string, left: any, right: any): unknown {
  switch (operator) {
    case '+':
      return left + right;
    case '-':
      return left - right;
    case '*':
      return left * right;
    case '/':
      return left / right;
    case '%':
      return left % right;
    case '&':
      return left & right;
    case '|':
      return left | right;
    case '^':
      return left ^ right;
    case '<<':
      return left << right;
    case '>>':
      return left >> right;
    case '>>>':
      return left >>> right;
    case '<':
      return left < right;
    case '<=':
      return left <= right;
    case '>':
      return left > right;
    case '>=':
      return left >= right;
    case '==':
      return left == right;
    case '!=':
      return left != right;
    case '===':
      return left === right;
    case '!==':
      return left !== right;
    default:
      throw new Error(`The baseline build records an unknown operator: ${operator}`);
  }
}

export interface ReachedMutants {
  readonly reached: readonly MutantId[];
  readonly differing: readonly MutantId[];
  readonly deferred?: readonly MutantId[];
}

export class ReachRecorder {
  readonly #evaluations: Float64Array;
  readonly #equalValues: Float64Array;
  readonly #deferred: Uint8Array;
  readonly #observed: Uint8Array;
  #touched: MutantId[] = [];

  constructor(highestMutant: MutantId) {
    this.#evaluations = new Float64Array(highestMutant + 1);
    this.#equalValues = new Float64Array(highestMutant + 1);
    this.#deferred = new Uint8Array(highestMutant + 1);
    this.#observed = new Uint8Array(highestMutant + 1);
  }

  #touch(id: MutantId): void {
    if (
      this.#evaluations[id] === 0 &&
      this.#equalValues[id] === 0 &&
      this.#deferred[id] === 0 &&
      this.#observed[id] === 0
    ) {
      this.#touched.push(id);
    }
  }

  #add(counts: Float64Array, id: MutantId): void {
    this.#touch(id);
    counts[id]! += 1;
  }

  readonly reach = (...ids: MutantId[]): void => {
    for (const id of ids) this.#add(this.#evaluations, id);
  };

  readonly defer = (...ids: MutantId[]): void => {
    for (const id of ids) {
      this.#touch(id);
      this.#deferred[id] = 1;
    }
  };

  readonly observe = (...ids: MutantId[]): void => {
    for (const id of ids) {
      this.#touch(id);
      this.#observed[id] = 1;
    }
  };

  readonly binary = (
    operator: string,
    left: unknown,
    right: unknown,
    ...shadows: Shadow[]
  ): unknown => {
    const value = applyBinary(operator, left, right);
    if (isComparable(left) && isComparable(right)) {
      for (let index = 0; index < shadows.length; index += 2) {
        const shadow = shadows[index + 1];
        const mutated = typeof shadow === 'string' ? applyBinary(shadow, left, right) : shadow;
        if (Object.is(value, mutated)) this.#add(this.#equalValues, shadows[index] as MutantId);
      }
    }
    return value;
  };

  readonly truth = (value: unknown, ...constants: Shadow[]): unknown => {
    for (let index = 0; index < constants.length; index += 2) {
      if (Boolean(value) === constants[index + 1]) {
        this.#add(this.#equalValues, constants[index] as MutantId);
      }
    }
    return value;
  };

  take(): ReachedMutants {
    const reached = this.#touched
      .filter((id) => this.#evaluations[id]! > 0 || this.#observed[id] === 1)
      .sort((left, right) => left - right);
    const differing = reached.filter(
      (id) => this.#evaluations[id]! > this.#equalValues[id]! || this.#observed[id] === 1,
    );
    const deferred = this.#touched
      .filter((id) => this.#deferred[id] === 1 && this.#evaluations[id] === 0 && this.#observed[id] === 0)
      .sort((left, right) => left - right);
    for (const id of this.#touched) {
      this.#evaluations[id] = 0;
      this.#equalValues[id] = 0;
      this.#deferred[id] = 0;
      this.#observed[id] = 0;
    }
    this.#touched = [];
    return deferred.length > 0 ? { reached, differing, deferred } : { reached, differing };
  }
}
