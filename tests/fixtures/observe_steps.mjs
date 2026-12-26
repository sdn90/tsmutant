import { readFileSync } from 'node:fs';
import { inspect } from 'node:util';
import { compile } from './compile.mjs';
import { baselineRecorder } from './switch_contract.mjs';

const TIME_LIMIT_MS = 5000;
const show = (value) => inspect(value, { depth: 6, breakLength: Infinity });

async function observe({ mode, code, active, budget }) {
  const __tsmutant = { active, ...baselineRecorder(budget) };
  const { overBudget } = __tsmutant;
  const events = [];
  const input = [];
  let eventsAtFirstStop = null;
  __tsmutant.overBudget = function () {
    eventsAtFirstStop ??= events.length;
    overBudget.call(this);
  };
  const log = (value) => {
    events.push(show(value));
    return value;
  };
  let outcome = 'returned';
  try {
    await compile(mode, code)({ __tsmutant, log, input }, TIME_LIMIT_MS);
  } catch (error) {
    outcome = `${error.name}: ${error.message}`;
  }
  const { steps, stoppedAt } = __tsmutant;
  return { events, eventsAtFirstStop, stoppedAt, steps, end: { outcome, input: show(input) } };
}

const observations = [];
for (const run of JSON.parse(readFileSync(0, 'utf8'))) observations.push(await observe(run));
process.stdout.write(JSON.stringify(observations), () => process.exit(0));
