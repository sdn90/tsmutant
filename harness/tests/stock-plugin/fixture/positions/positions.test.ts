import { assertRow, readName } from '../src/positions';

test('a failed assertion in a module', () => {
  assertRow({ name: 'wide', size: 11 });
});

test('an error in a module', () => {
  readName(undefined);
});

test('a failed assertion after a loop in the test file', () => {
  for (const value of [1]) expect(value).toBe(1);
  expect(1 + 1).toBe(3);
});
