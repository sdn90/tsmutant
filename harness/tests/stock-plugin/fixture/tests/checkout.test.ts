import { inject } from 'vitest';
import { total } from '@/checkout';

test('adds the price and the tax of each amount', () => {
  expect(total([1, 2])).toBe(2 + 3 + 4 + 3);
});

test('a setup file and a global setup file use a project module', () => {
  expect(globalThis.priceInSetup).toBe(2);
  expect(inject('priceInGlobalSetup')).toBe(10);
});
