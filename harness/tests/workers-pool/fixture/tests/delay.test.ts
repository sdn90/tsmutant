import { expect, it } from 'vitest';

import { delayed } from '../src/delay';

it('waits', async () => {
  expect(await delayed(1)).toBe(2);
});
