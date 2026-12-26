import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import type { EvidenceOutcome, MutantId } from '../../protocol.ts';
import { isLoopQuietForFork, loadForkAddon, type ForkAddon } from './fork.ts';

export type SnapshotTrialResult =
  | { readonly kind: 'outcome'; readonly outcome: EvidenceOutcome; readonly steps: number; readonly wallMs: number }
  | { readonly kind: 'needs-separate-load'; readonly reason: 'no-fork' | 'active-handle' | 'crashed' | 'null-branch-failed' };

const sleepMs = (ms: number): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

export async function runInForkedChild(
  addon: ForkAddon,
  wallClockLimitMs: number,
  runChild: () => Promise<{ readonly outcome: EvidenceOutcome; readonly steps: number }>,
): Promise<SnapshotTrialResult> {
  if (!isLoopQuietForFork()) {
    return { kind: 'needs-separate-load', reason: 'active-handle' };
  }

  const dir = mkdtempSync(join(tmpdir(), 'tsmutant-fork-'));
  const resultFile = join(dir, 'result.json');
  const started = performance.now();

  const pid = addon.forkProcess();
  if (pid === 0) {
    try {
      const result = await runChild();
      writeFileSync(resultFile, JSON.stringify(result));
      addon.exitNow(0);
    } catch (error) {
      const message = error instanceof Error ? `${error.name}: ${error.message}` : String(error);
      try {
        writeFileSync(
          resultFile,
          JSON.stringify({ outcome: { kind: 'failed', test: null, message }, steps: 0 }),
        );
      } catch {}
      addon.exitNow(0);
    }
  }

  try {
    const deadline = started + wallClockLimitMs;
    while (true) {
      const status = addon.waitChild(pid);
      if (status.exited) {
        const wallMs = performance.now() - started;
        if (status.signal !== 0 || status.code !== 0) {
          return { kind: 'needs-separate-load', reason: 'crashed' };
        }
        try {
          const parsed = JSON.parse(readFileSync(resultFile, 'utf8')) as {
            readonly outcome: EvidenceOutcome;
            readonly steps: number;
          };
          return { kind: 'outcome', outcome: parsed.outcome, steps: parsed.steps, wallMs };
        } catch {
          return { kind: 'needs-separate-load', reason: 'crashed' };
        }
      }
      if (performance.now() >= deadline) {
        addon.killChild(pid);
        return {
          kind: 'outcome',
          outcome: { kind: 'over-budget', limit: 'wall-clock' },
          steps: 0,
          wallMs: performance.now() - started,
        };
      }
      await sleepMs(1);
    }
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

export class SnapshotBoundary {
  readonly #addon: ForkAddon | null;
  #nullChecked = false;
  #isUsable = true;

  constructor(addon: ForkAddon | null = loadForkAddon()) {
    this.#addon = addon;
  }

  get isAvailable(): boolean {
    return this.#addon !== null && this.#isUsable;
  }

  async runTrial(
    mutant: MutantId,
    wallClockLimitMs: number,
    execute: (active: MutantId | 0) => Promise<{ readonly outcome: EvidenceOutcome; readonly steps: number }>,
  ): Promise<SnapshotTrialResult> {
    if (this.#addon === null || !this.#isUsable) {
      return { kind: 'needs-separate-load', reason: 'no-fork' };
    }
    const result = await runInForkedChild(this.#addon, wallClockLimitMs, () => execute(mutant));
    if (result.kind !== 'outcome') return result;

    if (result.outcome.kind !== 'passed' && !this.#nullChecked) {
      this.#nullChecked = true;
      const control = await runInForkedChild(this.#addon, wallClockLimitMs, () => execute(0));
      if (control.kind !== 'outcome' || control.outcome.kind !== 'passed') {
        this.#isUsable = false;
        return { kind: 'needs-separate-load', reason: 'null-branch-failed' };
      }
    }
    return result;
  }
}

export async function verifyForkStartCheck(): Promise<boolean> {
  const addon = loadForkAddon();
  if (addon === null) return false;
  let shared = 1;
  const boundary = new SnapshotBoundary(addon);

  const passResult = await boundary.runTrial(1, 5000, async (active) => {
    shared = active === 0 ? 1 : 99;
    return { outcome: { kind: 'passed' }, steps: 1 };
  });
  if (passResult.kind !== 'outcome' || passResult.outcome.kind !== 'passed' || shared !== 1) {
    return false;
  }

  const failResult = await boundary.runTrial(2, 5000, async (active) => {
    if (active === 2) {
      return { outcome: { kind: 'failed', test: 'probe', message: 'mutated' }, steps: 1 };
    }
    return { outcome: { kind: 'passed' }, steps: 1 };
  });
  return failResult.kind === 'outcome' && failResult.outcome.kind === 'failed';
}
