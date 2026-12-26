import { expect, it } from 'vitest';

import { countTo } from '../src/count';

it('counts', () => {
  expect(countTo(3)).toBe(3);
});
