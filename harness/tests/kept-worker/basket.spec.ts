import { beforeEach, expect, inject, it } from 'vitest';

import { add, items, roundAtLoad } from './src/basket.ts';

beforeEach(({ task }) => {
  Object.assign(task.meta, { roundAtLoad, items: [...items] });
});

it('starts with the item of its own load', () => {
  expect(items).toEqual([`loaded in round ${inject('round')}`]);
});

it('adds an item', () => {
  expect(add('pear')).toBe(2);
});

it('keeps the item for the next test', () => {
  expect(items).toHaveLength(2);
});
