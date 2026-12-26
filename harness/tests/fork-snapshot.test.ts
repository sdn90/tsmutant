import { equal, ok } from 'node:assert/strict';
import { test } from 'node:test';

import {
  SnapshotBoundary,
  verifyForkStartCheck,
} from '../stock/snapshot/file-snapshot.ts';
import { loadForkAddon } from '../stock/snapshot/fork.ts';

test('fork addon compiles, isolates child memory, and passes start check', async (t) => {
  const addon = loadForkAddon();
  if (addon === null) {
    t.skip('fork addon unavailable in this environment');
    return;
  }

  ok(await verifyForkStartCheck());

  let parentState = 'clean';
  const boundary = new SnapshotBoundary(addon);
  const res = await boundary.runTrial(7, 5000, async (active) => {
    parentState = `mutated-${active}`;
    return { outcome: { kind: 'passed' }, steps: 3 };
  });

  equal(parentState, 'clean');
  equal(res.kind, 'outcome');
  if (res.kind === 'outcome') {
    equal(res.outcome.kind, 'passed');
    equal(res.steps, 3);
  }
});

test('null-branch control rejects boundary when unmutated child also fails', async (t) => {
  const addon = loadForkAddon();
  if (addon === null) {
    t.skip('fork addon unavailable in this environment');
    return;
  }

  const boundary = new SnapshotBoundary(addon);
  const res = await boundary.runTrial(4, 5000, async () => ({
    outcome: { kind: 'failed', test: 'broken', message: 'fork broke it' },
    steps: 1,
  }));

  equal(res.kind, 'needs-separate-load');
  if (res.kind === 'needs-separate-load') {
    equal(res.reason, 'null-branch-failed');
  }
  equal(boundary.isAvailable, false);
});
