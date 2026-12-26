import { expect, it, vi } from 'vitest';

import { label } from '../src/label';

vi.mock('../src/currency', () => ({ currency: () => 'dollar' }));

it('uses the mocked currency', () => {
  expect(label(2)).toBe('2 dollar');
});
