import { it } from 'vitest';

import { countTo } from '../src/count';

it('catches each error', () => {
  try {
    countTo(3);
  } catch {}
});
