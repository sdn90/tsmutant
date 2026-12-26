import { describe, inject } from 'vitest';
import { test } from 'vitest';

import { add, items } from './src/basket.ts';

const pause = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

describe.concurrent('tests that overlap', () => {
  test('ends last', async ({ expect, task }) => {
    add('first');
    await pause(6);
    Object.assign(task.meta, { items: [...items] });
    expect(items).toContain('second');
  });

  test('ends first', async ({ expect }) => {
    await pause(1);
    add('second');
    expect(inject('round') % 4).not.toBe(0);
  });
});
