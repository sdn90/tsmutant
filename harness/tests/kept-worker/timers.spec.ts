import { afterEach, expect, it, vi } from 'vitest';

import { add, items } from './src/basket.ts';

afterEach(() => {
  vi.useRealTimers();
});

it('leaves timers that add items later', () => {
  setTimeout(() => add('late'), 1);
  setTimeout(() => add('later'), 60);
  expect(items).toHaveLength(1);
});

it('sees the first timer', async () => {
  await vi.waitFor(() => expect(items.at(-1)).toBe('late'), { timeout: 40, interval: 5 });
});

it('moves a fake clock', () => {
  vi.useFakeTimers();
  setTimeout(() => add('fake'), 60_000);
  vi.advanceTimersByTime(60_000);
  expect(items).toContain('fake');
});
