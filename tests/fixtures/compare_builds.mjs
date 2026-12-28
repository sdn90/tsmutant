import { readFileSync } from 'node:fs';
import { inspect } from 'node:util';
import vm from 'node:vm';
import { compile } from './compile.mjs';
import { baselineRecorder, mutantSwitch } from './switch_contract.mjs';

const EVENT_LIMIT = 300;
const SHORT_LIMIT_MS = 60;
const LONG_LIMIT_MS = 1000;
const NO_END = 'does not end';
const NOT_STOPPED = 'does not end and is not stopped by its step budget';
const show = (value) => inspect(value, { depth: 6, breakLength: Infinity });
const describe = (error) =>
  error instanceof Object && 'message' in error ? `${error.name}: ${error.message}` : show(error);

const COMPILE_FAILURE = 'does not compile';

function compileOrReport(mode, code) {
  try {
    return compile(mode, code);
  } catch (error) {
    return () => {
      throw new Error(`${COMPILE_FAILURE}: ${describe(error)}`);
    };
  }
}

async function observe(run, __tsmutant, newInput, limit = LONG_LIMIT_MS) {
  const events = [];
  const log = (...values) => {
    if (events.length < EVENT_LIMIT) events.push(values.map(show).join(' '));
    return values[0];
  };
  const input = newInput(log);
  try {
    events.push(`result ${show(await run({ __tsmutant, log, input }, limit))}`);
  } catch (error) {
    if (error?.code === 'ERR_SCRIPT_EXECUTION_TIMEOUT') return __tsmutant ? NOT_STOPPED : NO_END;
    events.push(`error ${describe(error)}`);
  }
  if (__tsmutant?.stoppedAt.length) return NO_END;
  return events.join('\n');
}

async function observePair(observeMutated, observeSwitched) {
  const switched = await observeSwitched();
  const mutated = await observeMutated(SHORT_LIMIT_MS);
  if (mutated === switched || mutated !== NO_END) return [mutated, switched];
  return [await observeMutated(LONG_LIMIT_MS), switched];
}

async function compare({ name, mode, inputs, original, mutant, baseline, unified, references }) {
  const violations = [];
  const noticed = new Set();
  const statistics = { reached: 0, equalValue: 0 };
  const expectEqual = (rule, text, actual, expected) => {
    if (actual !== expected) violations.push(`${name} ${text} ${rule}\n--- actual\n${actual}\n--- expected\n${expected}`);
  };
  const [runOriginal, runMutant, runBaseline] = [original, mutant, baseline].map((code) => compileOrReport(mode, code));
  const runUnified = unified === undefined ? undefined : compileOrReport(mode, unified);
  const runReferences = references.map(([id, code]) => [id, compileOrReport(mode, code)]);
  for (const text of inputs) {
    const newInput = vm.runInThisContext(`(log) => (${text})`);
    const plain = await observe(runOriginal, undefined, newInput);
    if (plain.includes(COMPILE_FAILURE)) violations.push(`${name}: the original ${plain}`);
    const recorder = baselineRecorder();
    const inactive = mutantSwitch();
    expectEqual('mutant build with no mutant', text, await observe(runMutant, inactive, newInput), plain);
    expectEqual('baseline build', text, await observe(runBaseline, recorder, newInput), plain);
    expectEqual('steps of the mutant build against the baseline build', text, inactive.steps, recorder.steps);
    const unifiedRecorder = runUnified === undefined ? undefined : { ...baselineRecorder(), active: 0 };
    const unifiedInactive = runUnified === undefined ? undefined : mutantSwitch();
    if (runUnified !== undefined) {
      expectEqual('unified build with no mutant', text, await observe(runUnified, unifiedInactive, newInput), plain);
      expectEqual('unified build recording', text, await observe(runUnified, unifiedRecorder, newInput), plain);
      expectEqual('steps of the unified build against the baseline build', text, unifiedInactive.steps, recorder.steps);
      expectEqual('steps of the unified recording against the baseline build', text, unifiedRecorder.steps, recorder.steps);
    }
    for (const [id, runReference] of runReferences) {
      const [mutated, switched] = await observePair(
        (limit) => observe(runReference, undefined, newInput, limit),
        () => observe(runMutant, mutantSwitch(id), newInput),
      );
      expectEqual(`mutant ${id} against its reference`, text, switched, mutated);
      if (runUnified !== undefined) {
        const [, unifiedSwitched] = await observePair(
          (limit) => observe(runReference, undefined, newInput, limit),
          () => observe(runUnified, mutantSwitch(id), newInput),
        );
        expectEqual(`unified mutant ${id} against its reference`, text, unifiedSwitched, mutated);
        if (!unifiedRecorder.differs(id)) {
          expectEqual(`unified mutant ${id} has no recorded difference`, text, unifiedSwitched, plain);
        }
      }
      if (mutated !== plain) noticed.add(id);
      if (recorder.reached(id)) statistics.reached++;
      if (!recorder.differs(id)) {
        if (recorder.reached(id)) statistics.equalValue++;
        expectEqual(`mutant ${id} has no recorded difference`, text, switched, plain);
      }
    }
  }
  const unnoticed = references.map(([id]) => id).filter((id) => !noticed.has(id));
  return { name, violations, unnoticed, mutants: references.length, ...statistics };
}

const reports = [];
for (const fixture of JSON.parse(readFileSync(0, 'utf8'))) reports.push(await compare(fixture));
process.stdout.write(JSON.stringify(reports), () => process.exit(0));
