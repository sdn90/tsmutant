import { expect, inject, it, vi } from 'vitest';

import { add } from './src/basket.ts';
import { rate, table } from './src/rates.ts';

const { fixedRate } = vi.hoisted(() => ({ fixedRate: 1000 }));

vi.mock('./src/rates.ts', () => ({ rate: vi.fn(() => fixedRate + inject('round')), table: {} }));
vi.mock('./src/basket.ts', { spy: true });

it('uses the replaced module', () => {
  expect(rate()).toBe(1000 + inject('round'));
  expect(rate).toHaveBeenCalledTimes(1);
  expect(table).toEqual({});
});

it('uses the spied module', () => {
  add('pear');
  expect(add).toHaveBeenCalledTimes(1);
  expect(add).toHaveReturnedWith(2);
});

it('loads the original on request', async () => {
  const original = await vi.importActual<typeof import('./src/rates.ts')>('./src/rates.ts');
  expect(original.rate()).toBe(inject('round'));
});
