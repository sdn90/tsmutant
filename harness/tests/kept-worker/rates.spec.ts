import { expect, inject, it, vi } from 'vitest';

import { rate, table } from './src/rates.ts';

it('has the real rate', () => {
  expect(rate()).toBe(inject('round'));
  expect(vi.isMockFunction(table.base)).toBe(false);
});

it('leaves a spy', () => {
  vi.spyOn(table, 'base').mockReturnValue(-1);
  expect(table.base()).toBe(-1);
});
