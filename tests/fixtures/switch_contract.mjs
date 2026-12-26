const binaryOperators = {
  '+': (left, right) => left + right,
  '-': (left, right) => left - right,
  '*': (left, right) => left * right,
  '/': (left, right) => left / right,
  '%': (left, right) => left % right,
  '&': (left, right) => left & right,
  '|': (left, right) => left | right,
  '^': (left, right) => left ^ right,
  '<<': (left, right) => left << right,
  '>>': (left, right) => left >> right,
  '>>>': (left, right) => left >>> right,
  '<': (left, right) => left < right,
  '<=': (left, right) => left <= right,
  '>': (left, right) => left > right,
  '>=': (left, right) => left >= right,
  '==': (left, right) => left == right,
  '!=': (left, right) => left != right,
};

const { is: isSameValue, seal } = Object;

const isComparable = (value) => typeof value === 'number' || typeof value === 'string' || typeof value === 'boolean';

const newCounts = () => ({ __proto__: null });
const count = (counts, id) => {
  counts[id] = (counts[id] ?? 0) + 1;
};

const DEFAULT_BUDGET = 10_000;

export class OverBudget extends Error {
  name = 'OverBudget';
}

const loopSteps = (budget) => ({
  steps: 0,
  budget,
  stoppedAt: [],
  overBudget() {
    this.stoppedAt[this.stoppedAt.length] = this.steps;
    throw new OverBudget(`more than ${this.budget} loop steps`);
  },
});

export const mutantSwitch = (active = 0, budget = DEFAULT_BUDGET) => seal({ active, ...loopSteps(budget) });

export function baselineRecorder(budget = DEFAULT_BUDGET) {
  const evaluations = newCounts();
  const equalValues = newCounts();

  return {
    ...loopSteps(budget),
    reach(...ids) {
      for (let index = 0; index < ids.length; index++) count(evaluations, ids[index]);
    },
    binary(operator, left, right, ...shadows) {
      const value = binaryOperators[operator](left, right);
      if (isComparable(left) && isComparable(right)) {
        for (let index = 0; index < shadows.length; index += 2) {
          const shadow = shadows[index + 1];
          const mutated = typeof shadow === 'boolean' ? shadow : binaryOperators[shadow](left, right);
          if (isSameValue(value, mutated)) count(equalValues, shadows[index]);
        }
      }
      return value;
    },
    truth(value, ...constants) {
      for (let index = 0; index < constants.length; index += 2) {
        if (!!value === constants[index + 1]) count(equalValues, constants[index]);
      }
      return value;
    },
    reached: (id) => id in evaluations,
    differs: (id) => (evaluations[id] ?? 0) > (equalValues[id] ?? 0),
  };
}
