// @vitest-environment jsdom
import { expect, it } from 'vitest';

const pause = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

it('has no change from a timer of an earlier run', async () => {
  await pause(20);
  expect(document.title).toBe('');
});

it('leaves timers', () => {
  setTimeout(() => {
    document.title = 'late';
  }, 15);
  setInterval(() => {
    document.title = 'interval';
  }, 15);
});
