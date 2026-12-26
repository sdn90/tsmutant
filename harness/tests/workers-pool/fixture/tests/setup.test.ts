import { expect, it } from 'vitest';

it('has a region', () => {
  expect(Reflect.get(globalThis, 'region')).toBe('eu');
});
