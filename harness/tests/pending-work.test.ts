import { equal } from 'node:assert/strict';
import { test } from 'node:test';

import { nextEventLoopTurn } from '../realm/clock.ts';
import { trackPendingWork } from '../realm/pending-work.ts';

test('the wait of the harness for the next event loop turn is pending work until the turn comes', async () => {
  const pendingWork = trackPendingWork();
  equal(pendingWork.canContinue(), false);

  const turn = nextEventLoopTurn();
  equal(pendingWork.canContinue(), true);

  await turn;
  equal(pendingWork.canContinue(), false);
});
