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

export const mutantSwitch = (active = 0, budget = DEFAULT_BUDGET) =>
  seal({
    active,
    record: false,
    evalBinary: (operator, left, right) => binaryOperators[operator](left, right),
    evalTruth: (value) => value,
    literal(target, entries, wholeIds = []) {
      if (active !== 0 && wholeIds.includes(active)) return {};
      if (active === 0) return target;
      for (const [key, id, make] of entries) {
        if (id === active) target[key] = typeof make === 'function' ? make() : make;
      }
      return target;
    },
    spread: (...sources) => Object.assign({}, ...sources),
    ...loopSteps(budget),
  });

export function baselineRecorder(budget = DEFAULT_BUDGET) {
  const evaluations = newCounts();
  const equalValues = newCounts();
  const deferred = newCounts();
  const observed = newCounts();
  const OBSERVED = Symbol.for('tsmutant.observed');

  const observeAll = (meta) => {
    for (const id of meta.wholeIds) count(observed, id);
    for (const list of meta.fields.values()) {
      for (const id of list) count(observed, id);
    }
  };

  const wrap = (target, entries, wholeIds = []) => {
    const fields = new Map();
    for (const [key, id] of entries) {
      count(deferred, id);
      let list = fields.get(key);
      if (!list) {
        list = [];
        fields.set(key, list);
      }
      list.push(id);
    }
    for (const id of wholeIds) count(deferred, id);
    if (fields.size === 0 && wholeIds.length === 0) return target;
    const meta = { target, fields, wholeIds };
    return new Proxy(target, {
      get(obj, prop, receiver) {
        if (prop === OBSERVED) return meta;
        if (typeof prop === 'string') {
          for (const id of wholeIds) count(observed, id);
          const list = fields.get(prop);
          if (list) for (const id of list) count(observed, id);
        } else {
          observeAll(meta);
        }
        return Reflect.get(obj, prop, receiver);
      },
      has(obj, prop) { observeAll(meta); return Reflect.has(obj, prop); },
      ownKeys(obj) { observeAll(meta); return Reflect.ownKeys(obj); },
      getOwnPropertyDescriptor(obj, prop) { observeAll(meta); return Reflect.getOwnPropertyDescriptor(obj, prop); },
      set(obj, prop, value, receiver) { observeAll(meta); return Reflect.set(obj, prop, value, receiver); },
      deleteProperty(obj, prop) { observeAll(meta); return Reflect.deleteProperty(obj, prop); },
      defineProperty(obj, prop, desc) { observeAll(meta); return Reflect.defineProperty(obj, prop, desc); },
      setPrototypeOf(obj, proto) { observeAll(meta); return Reflect.setPrototypeOf(obj, proto); },
      preventExtensions(obj) { observeAll(meta); return Reflect.preventExtensions(obj); },
      isExtensible(obj) { observeAll(meta); return Reflect.isExtensible(obj); },
    });
  };

  return {
    ...loopSteps(budget),
    record: true,
    reach(...ids) {
      for (let index = 0; index < ids.length; index++) count(evaluations, ids[index]);
    },
    evalBinary(operator, left, right, ...shadows) {
      return this.binary(operator, left, right, ...shadows);
    },
    evalTruth(value, ...constants) {
      return this.truth(value, ...constants);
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
    literal(target, entries, wholeIds = []) {
      return wrap(target, entries, wholeIds);
    },
    spread(...sources) {
      const merged = {};
      const mergedFields = new Map();
      const mergedWholeIds = new Set();
      let hasObserved = false;
      for (const source of sources) {
        if (source != null && typeof source === 'object' && source[OBSERVED]) {
          hasObserved = true;
          const meta = source[OBSERVED];
          for (const id of meta.wholeIds) mergedWholeIds.add(id);
          for (const key of Object.keys(meta.target)) {
            merged[key] = meta.target[key];
            const list = meta.fields.get(key);
            if (list) mergedFields.set(key, list);
            else mergedFields.delete(key);
          }
        } else if (source != null) {
          const obj = Object(source);
          for (const key of Object.keys(obj)) {
            merged[key] = obj[key];
            mergedFields.delete(key);
          }
        }
      }
      if (!hasObserved) return merged;
      const entries = [];
      for (const [key, list] of mergedFields) {
        for (const id of list) entries.push([key, id]);
      }
      return wrap(merged, entries, [...mergedWholeIds]);
    },
    reached: (id) => id in evaluations || id in deferred || id in observed,
    differs: (id) => (evaluations[id] ?? 0) > (equalValues[id] ?? 0) || id in observed,
  };
}
