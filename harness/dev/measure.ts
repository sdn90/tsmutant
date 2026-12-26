import { readFileSync } from 'node:fs';

import { readManifest } from '../build/manifest.ts';
import { Harness } from '../harness.ts';
import { now } from '../realm/clock.ts';
import { takeFingerprint } from '../realm/fingerprint.ts';
import { parseProjectSettings } from '../settings/project-settings.ts';
import { mutantWithoutEffect } from './build-project.ts';
import { prepareCorpus } from './corpus.ts';

const warmups = 5;
const samplesPerFile = 20;
const longestSampledFileMs = 20;

const median = (values: readonly number[]): number =>
  values.toSorted((left, right) => left - right)[Math.floor(values.length / 2)] ?? Number.NaN;

function summary(values: readonly number[]): string {
  const sorted = values.toSorted((left, right) => left - right);
  const at = (share: number): string =>
    `${(sorted[Math.min(sorted.length - 1, Math.floor(share * sorted.length))]! * 1000).toFixed(0)} µs`;
  return `p50 ${at(0.5)}, p90 ${at(0.9)}, p99 ${at(0.99)}, max ${at(1)}`;
}

const source = process.env['TSMUTANT_CORPUS'];
if (source === undefined) throw new Error('Set TSMUTANT_CORPUS');
const corpus = await prepareCorpus(source);
const manifest = readManifest(corpus.build);
process.chdir(corpus.root);
const harness = new Harness(manifest, parseProjectSettings(readFileSync(corpus.settings, 'utf8')));
const { specApi, session } = await harness.surroundings();
process.on('unhandledRejection', session.noteUnhandledError);
console.log = () => {};

let bodyMs = 0;
const { handlerOf } = specApi;
Object.assign(specApi, {
  handlerOf(test: Parameters<typeof handlerOf>[0]) {
    const handler = handlerOf(test);
    if (handler === undefined) return undefined;
    return (context: Parameters<typeof handler>[0]) => {
      const started = now();
      const count = (): void => {
        bodyMs += now() - started;
      };
      let returned: unknown;
      try {
        returned = handler(context);
      } finally {
        if (!(returned instanceof Promise)) count();
      }
      return returned instanceof Promise ? returned.finally(count) : returned;
    };
  },
});

const loads: number[] = [];
const overheads: number[] = [];
let bodies = 0;
for (const file of manifest.testFiles.keys()) {
  const run = async () => {
    bodyMs = 0;
    const { outcome, loadMs, wallMs } = await harness.evidence({
      kind: 'evidence',
      request: 0,
      file,
      mutant: mutantWithoutEffect,
      selection: { kind: 'whole' },
      knownFailing: [],
      stepBudget: { outsideTests: Number.MAX_SAFE_INTEGER, tests: {} },
      timerBudget: { outsideTests: Number.MAX_SAFE_INTEGER, tests: {} },
      wallClockLimitMs: 30_000,
    });
    return { outcome, loadMs, overheadMs: wallMs - bodyMs, wallMs, bodyMs };
  };
  const first = await run();
  if (first.outcome.kind !== 'passed' || first.wallMs > longestSampledFileMs * 5) continue;
  const samples = [];
  for (let index = 0; index < warmups + samplesPerFile; index += 1) samples.push(await run());
  const measured = samples.slice(warmups);
  loads.push(median(measured.map(({ loadMs }) => loadMs)));
  overheads.push(median(measured.map(({ overheadMs }) => overheadMs)));
  bodies += median(measured.map((sample) => sample.bodyMs));
}
const fingerprints = Array.from({ length: 1000 }, () => {
  const started = now();
  takeFingerprint();
  return now() - started;
});
process.stdout.write(
  [
    `${loads.length} files, ${samplesPerFile} samples each after ${warmups} warm-up runs, median for each file`,
    `clean instance plus collection: ${summary(loads)}`,
    `whole file above test bodies:   ${summary(overheads)}`,
    `sum of test bodies ${bodies.toFixed(1)} ms, sum above them ${overheads.reduce((total, value) => total + value, 0).toFixed(1)} ms`,
    `one fingerprint: ${summary(fingerprints)}`,
    '',
  ].join('\n'),
  () => process.exit(0),
);
