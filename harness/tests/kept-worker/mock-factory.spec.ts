import { expect, it, vi } from 'vitest';

import { rate } from './src/rates.ts';

vi.mock('./src/rates.ts', () => ({ rate: () => 3 }));

it('has the module of the factory', () => {
  expect(rate()).toBe(3);
});
