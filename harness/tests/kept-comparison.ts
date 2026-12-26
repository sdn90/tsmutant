import { deepEqual } from 'node:assert/strict';
import { randomInt } from 'node:crypto';
import type { TestContext } from 'node:test';

import type { InlineConfig } from 'vitest/node';

import { observe, openKeptLane, openLane } from './kept-vitest.ts';
import type { KeptLane } from './kept-vitest.ts';

export async function compareRandomRuns(
  context: TestContext,
  settings: InlineConfig,
  specs: readonly string[],
  runs: number,
): Promise<KeptLane> {
  const stock = await openLane(context, settings);
  const kept = await openKeptLane(context, settings);
  const order: string[] = [];
  const outcomes = new Map<string, Set<string>>();
  for (let round = 1; round <= runs; round++) {
    const spec = specs[randomInt(specs.length)]!;
    order.push(`${spec} ${round}`);
    const [inNew, inKept] = await Promise.all([stock.run(spec, round), kept.run(spec, round)]);
    deepEqual(observe(inKept), observe(inNew), `after ${order.slice(-10).join(', ')}`);
    const outcome = inNew.kind === 'finished' ? inNew.testModule.state() : inNew.kind;
    outcomes.set(spec, (outcomes.get(spec) ?? new Set()).add(outcome));
  }
  const seen = [...outcomes].map(([spec, states]) => `${spec} ${[...states].join('+')}`);
  context.diagnostic(`${runs} equal runs in ${settings.pool}: ${seen.join(', ')}`);
  return kept;
}
