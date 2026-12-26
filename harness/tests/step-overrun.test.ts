import { deepEqual } from 'node:assert/strict';
import { test } from 'node:test';

import { StepOverrun } from '../stock/step-overrun.ts';

const seenAfterEach = (overrun: StepOverrun, outputs: readonly string[]): boolean[] =>
  outputs.map((output) => {
    overrun.read(output);
    return overrun.isSeen;
  });

test('a step signal is seen in one output, and in outputs that split it', () => {
  const { signal } = new StepOverrun();
  for (let cut = 1; cut < signal.length; cut++) {
    const overrun = new StepOverrun();
    const text = `before ${overrun.signal} after`;
    const outputs = ['before ', text.slice(7, 7 + cut), text.slice(7 + cut), 'later'];
    deepEqual(seenAfterEach(overrun, outputs), [false, false, true, true]);
  }
});

test('the step signal of another run is not seen', () => {
  deepEqual(seenAfterEach(new StepOverrun(), [new StepOverrun().signal]), [false]);
});
