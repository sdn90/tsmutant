import { expect, inject, test } from 'vitest';

import { uses, valueAtLoad } from './loads.ts';

declare module 'vitest' {
  interface ProvidedContext {
    tsmutantStartCheck: { readonly value: number; readonly isRenewed: boolean };
  }
  interface TaskMeta {
    tsmutantStartCheck?: object;
  }
}

test('reports the state that the run found', async ({ task }) => {
  uses.count += 1;
  const { value, isRenewed } = inject('tsmutantStartCheck');
  const traces = isRenewed
    ? (await import('./process-traces.ts')).findAndLeaveTraces()
    : undefined;
  task.meta.tsmutantStartCheck = { valueAtLoad, value, uses: uses.count, traces };
  expect(uses.count).toBe(1);
});

test('fails for an odd value', () => {
  expect(valueAtLoad % 2).toBe(0);
});
