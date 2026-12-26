import type { File, Test } from '@vitest/runner';
import { beforeAll, beforeEach } from 'vitest';

import type { BaselineTest, Reach, TestId } from '../../protocol.ts';
import { combine, reachNothing } from '../../run/baseline.ts';
import { ReachRecorder } from '../../run/reach.ts';
import { baselineSwitch } from '../../run/switch.ts';
import { takeClockNotes } from './clock-notes.ts';
import { concurrentUnits } from './concurrent-units.ts';
import { describeErrors, errorsOf, suitesWithErrors } from './failures.ts';
import { testHost } from './host.ts';
import type { BaselinePlan } from './plan.ts';
import type { RunRecord } from './setup.ts';
import { TestBodies } from './test-bodies.ts';
import { identifyTests } from './test-ids.ts';

interface Unit {
  readonly tests: readonly Test[];
  running: number;
  reach: Reach;
}

const wasRun = ({ result }: Test): boolean => result?.state === 'pass' || result?.state === 'fail';

export function recordBaseline(
  file: File,
  { earlierTests }: BaselinePlan,
  highestMutant: number,
): RunRecord {
  const recorder = new ReachRecorder(highestMutant);
  const mutantSwitch = baselineSwitch(recorder);
  const clock = takeClockNotes();
  const units = new Map<Test, Unit>();
  const bodies = new TestBodies();
  let tests: ReadonlyMap<TestId, Test> | undefined;
  let outsideTests = reachNothing;
  let openUnits = 0;
  let reachBeforeModule = reachNothing;

  const takeReachSinceModule = (): Reach => {
    const { steps, evaluations } = mutantSwitch;
    mutantSwitch.steps = 0;
    mutantSwitch.evaluations = 0;
    return { ...recorder.take(), steps, evaluations, ...clock.take() };
  };

  const takeReach = (): Reach => {
    const reach = combine(reachBeforeModule, takeReachSinceModule());
    reachBeforeModule = reachNothing;
    return reach;
  };

  mutantSwitch.moduleStarted = () => {
    if (openUnits > 0) reachBeforeModule = combine(reachBeforeModule, takeReachSinceModule());
  };
  mutantSwitch.moduleEnded = () => {
    if (openUnits === 0) return;
    const ofModule = takeReachSinceModule();
    const { isTimeSensitive } = ofModule;
    outsideTests = combine(outsideTests, ofModule);
    reachBeforeModule = combine(reachBeforeModule, { ...reachNothing, isTimeSensitive });
  };

  const withTimeSensitivityOfHost = (reach: Reach): Reach => ({
    ...reach,
    isTimeSensitive: reach.isTimeSensitive || testHost.hasClocksWithoutNotes(),
  });

  beforeAll(() => {
    tests = identifyTests(file, earlierTests);
    for (const unitTests of concurrentUnits(file)) {
      const unit: Unit = { tests: unitTests, running: 0, reach: reachNothing };
      for (const test of unitTests) units.set(test, unit);
    }
    bodies.observe(file);
  });

  beforeEach(({ task, onTestFinished }) => {
    const unit = units.get(task)!;
    if (unit.running === 0) {
      outsideTests = combine(outsideTests, takeReach());
      openUnits += 1;
    }
    unit.running += 1;
    onTestFinished(() => {
      unit.running -= 1;
      if (unit.running > 0) return;
      unit.reach = combine(unit.reach, takeReach());
      openUnits -= 1;
    });
  });

  const collectedTests = (): ReadonlyMap<TestId, Test> =>
    (tests ??= identifyTests(file, earlierTests));

  const describeTest = (id: TestId, test: Test): BaselineTest => {
    if (!wasRun(test)) return { id, outcome: 'skipped' };
    const wallMs = test.result?.duration ?? 0;
    const reach = withTimeSensitivityOfHost(units.get(test)!.reach);
    if (test.result?.state === 'pass') return { id, outcome: 'passed', wallMs, ...reach };
    const errors = errorsOf(test);
    const isInBody = test.fails === true || bodies.hasAllErrorsOf(test);
    return {
      id,
      outcome: 'failed',
      failedIn: isInBody ? 'body' : 'outside-body',
      message: describeErrors(errors),
      wallMs,
      ...reach,
    };
  };

  return {
    mutantSwitch,
    tests: () => [...collectedTests().keys()],
    result() {
      if (openUnits === 0) outsideTests = combine(outsideTests, takeReach());
      const ids = new Map([...collectedTests()].map(([id, test]) => [test, id]));
      const groups = [...new Set(units.values())].map((unit) => unit.tests.filter(wasRun));
      return {
        kind: 'baseline',
        outcome: {
          kind: 'completed',
          tests: [...collectedTests()].map(([id, test]) => describeTest(id, test)),
          outsideTests: withTimeSensitivityOfHost(outsideTests),
          concurrentGroups: groups
            .filter((group) => group.length > 1)
            .map((group) => group.map((test) => ids.get(test)!)),
          fileErrors: suitesWithErrors(file).map((suite) => describeErrors(errorsOf(suite))),
        },
      };
    },
  };
}
