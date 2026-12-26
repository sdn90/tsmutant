import { build, highestMutant } from 'virtual:tsmutant/build';
import { inject, TestRunner } from 'vitest';

import type { TestId } from '../../protocol.ts';
import type { MutantSwitch } from '../../run/switch.ts';
import { recordBaseline } from './baseline.ts';
import { recordEvidenceBatch } from './batch.ts';
import { recordEvidence } from './evidence.ts';
import { testHost } from './host.ts';
import type { RunPlan, RunReport, RunResult } from './plan.ts';
import { recordVisit } from './visit.ts';

export interface RunRecord {
  readonly mutantSwitch: MutantSwitch;
  readonly tests: () => readonly TestId[];
  readonly result: () => RunResult;
}

const plan = inject('tsmutantRun') as RunPlan | undefined;

if (plan !== undefined) {
  if ((plan.kind === 'baseline') !== (build === 'baseline')) {
    throw new Error(`The ${build} build cannot do a run of the kind ${plan.kind}`);
  }
  const { file } = TestRunner.getCurrentSuite();
  if (file === undefined) throw new Error('vitest gave no test file to its setup files');
  const record =
    plan.kind === 'baseline'
      ? recordBaseline(file, plan, highestMutant)
      : plan.kind === 'evidence-batch'
        ? recordEvidenceBatch(file, plan)
        : plan.kind === 'visit'
          ? recordVisit(file, plan)
          : recordEvidence(file, plan);
  Object.assign(globalThis, { __tsmutant: record.mutantSwitch });
  const processorTime = testHost.startProcessorMeter();
  const endsWithoutDuration = new Set(['fail', 'skip', 'todo']);
  const isFinished = (): boolean =>
    file.result?.duration !== undefined || endsWithoutDuration.has(file.result?.state ?? 'run');
  const report = (): RunReport | undefined => {
    if (!isFinished()) return undefined;
    return { ...record.result(), tests: record.tests(), processor: processorTime() };
  };
  Object.defineProperty(file.meta, 'tsmutantRun', { enumerable: true, get: report });
}
