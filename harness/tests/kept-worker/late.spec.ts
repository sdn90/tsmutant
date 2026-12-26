import timers from 'node:timers';

import { inject, it } from 'vitest';

it('writes after its run ended', () => {
  if (inject('round') === 1) timers.setTimeout(() => console.log('late'), 30);
});
