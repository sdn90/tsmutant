import { expect, it, vi } from 'vitest';

import { rate } from './src/rates.ts';

vi.mock('./src/rates.ts');

it('has a test double of the real module', () => {
  expect(rate()).toBeUndefined();
  vi.mocked(rate).mockReturnValue(7);
  expect(rate()).toBe(7);
});
