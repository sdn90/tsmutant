import { readFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { parseArgs } from 'node:util';

const { values, positionals } = parseArgs({
  allowPositionals: true,
  options: {
    seed: { type: 'string', default: '1' },
    detected: { type: 'string', default: '800' },
    'no-coverage': { type: 'string', default: '200' },
    'least-in-folder': { type: 'string', default: '10' },
  },
});
const report = JSON.parse(readFileSync(positionals[0], 'utf8'));

let state = BigInt(values.seed);
function random() {
  state = (state * 6364136223846793005n + 1442695040888963407n) % 2n ** 64n;
  return Number(state >> 32n) / 2 ** 32;
}

function sample(items, size) {
  const pool = [...items];
  const chosen = Math.min(size, pool.length);
  for (let index = 0; index < chosen; index += 1) {
    const other = index + Math.floor(random() * (pool.length - index));
    [pool[index], pool[other]] = [pool[other], pool[index]];
  }
  return pool.slice(0, chosen);
}

const mutants = Object.entries(report.files).flatMap(([file, { mutants }]) =>
  mutants.map(({ id, status }) => ({ id: Number(id), status, folder: dirname(file) }))
);
const withStatus = (...statuses) => mutants.filter(({ status }) => statuses.includes(status));
const detected = withStatus('Killed', 'Timeout');
const share = Number(values.detected) / detected.length;
const detectedSample = Object.values(Object.groupBy(detected, ({ folder }) => folder)).flatMap(inFolder =>
  sample(inFolder, Math.max(Number(values['least-in-folder']), Math.ceil(inFolder.length * share)))
);
const chosen = [
  ...withStatus('Survived'),
  ...sample(withStatus('NoCoverage'), Number(values['no-coverage'])),
  ...detectedSample,
];
console.log(
  chosen
    .map(({ id }) => id)
    .sort((left, right) => left - right)
    .join(',')
);
