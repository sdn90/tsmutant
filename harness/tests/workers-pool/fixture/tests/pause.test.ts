import { expect, it } from 'vitest';

import { isEndless } from '../src/pause';

const spinWhile = new Function('condition', 'while (condition) {}');

it('ends', () => {
  spinWhile(isEndless(1));
  expect(isEndless(2000)).toBe(true);
});
