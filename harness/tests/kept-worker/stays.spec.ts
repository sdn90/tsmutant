import { expect, it } from 'vitest';

it('leaves a global that cannot be deleted', () => {
  expect('fixed' in globalThis).toBe(false);
  Object.defineProperty(globalThis, 'fixed', { value: 1 });
});
