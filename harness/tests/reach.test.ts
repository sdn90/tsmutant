import { deepEqual } from 'node:assert/strict';
import { test } from 'node:test';

import { ReachRecorder } from '../run/reach.ts';

interface ContractRecorder {
  reach(...ids: number[]): void;
  binary(operator: string, left: unknown, right: unknown, ...shadows: unknown[]): unknown;
  truth(value: unknown, ...constants: unknown[]): unknown;
  reached(id: number): boolean;
  differs(id: number): boolean;
}

const contract = (await import(
  new URL('../../tests/fixtures/switch_contract.mjs', import.meta.url).href
)) as { baselineRecorder(): ContractRecorder };

const operators = [
  '+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>', '>>>', '<', '<=', '>', '>=', '==', '!=',
] as const;
const operands = [0, -0, 1, 2, -1, NaN, Infinity, '', '1', 'a', true, false, null, undefined, 3n];

function outcomeOf(step: () => unknown): unknown {
  try {
    return step();
  } catch (error) {
    return (error as Error).name;
  }
}

test('the recorder follows the switch contract for each operator and operand pair', () => {
  for (const operator of operators) {
    for (const shadow of [...operators, true, false]) {
      const recorder = new ReachRecorder(2);
      for (const left of operands) {
        for (const right of operands) {
          const expected = contract.baselineRecorder();
          const results = [recorder, expected].map((switchObject) =>
            outcomeOf(() => {
              switchObject.reach(1, 2);
              return switchObject.binary(operator, left, right, 1, shadow, 2, operator);
            }),
          );
          deepEqual(results[0], results[1]);
          deepEqual(
            recorder.take(),
            { reached: [1, 2], differing: [1, 2].filter((id) => expected.differs(id)) },
            `${String(left)} ${operator} ${String(right)} against ${shadow}`,
          );
        }
      }
    }
  }
});

test('one evaluation that differs is enough, and take starts a new count', () => {
  const recorder = new ReachRecorder(3);
  for (const value of ['', 'text', '']) {
    recorder.reach(1, 2, 3);
    recorder.truth(value, 1, false, 2, true, 3, value !== '');
  }
  deepEqual(recorder.take(), { reached: [1, 2, 3], differing: [1, 2] });
  recorder.reach(1);
  recorder.truth('', 1, false);
  deepEqual(recorder.take(), { reached: [1], differing: [] });
  deepEqual(recorder.take(), { reached: [], differing: [] });
});
