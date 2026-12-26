import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { loadavg, tmpdir } from 'node:os';
import { join } from 'node:path';
import { performance } from 'node:perf_hooks';
import { pathToFileURL } from 'node:url';

import { json, list, object, text } from '../parse.ts';
import { stockPathPlugins } from '../stock/plugin/plugin.ts';
import { vitestDirectory } from '../vitest/location.ts';

const sides = ['stock', 'baseline', 'mutant'] as const;
type Side = (typeof sides)[number];

interface Measurement {
  readonly modules: number;
  readonly failed: number;
  readonly instrumented: number;
  readonly megabytes: number;
  readonly wallMs: number;
  readonly processorMs: number;
}

async function transformEachModule(
  root: string,
  instrumentedSource: string,
  side: Side,
): Promise<Measurement> {
  const path = join(instrumentedSource, 'manifest.json');
  const manifest = object(json(readFileSync(path, 'utf8'), path), path);
  const files = list(object)(manifest['modules'], 'modules')
    .map(({ id }, index) => text(id, `modules[${index}].id`))
    .filter((id) => id.startsWith(join(root, 'src/')));
  const cacheDirectory = mkdtempSync(join(tmpdir(), 'tsmutant-measure-'));
  process.chdir(root);
  const entry = pathToFileURL(join(vitestDirectory(root), 'dist/node.js')).href;
  const { createVitest } = (await import(entry)) as typeof import('vitest/node');
  const plugins =
    side === 'stock' ? [] : stockPathPlugins({ instrumentedSource, build: side, cacheDirectory });
  const vitest = await createVitest(
    'test',
    { root, watch: false },
    { plugins, cacheDir: cacheDirectory },
  );
  const environment = vitest.getRootProject().vite.environments['ssr']!;
  const processor = process.cpuUsage();
  const started = performance.now();
  const results = await Promise.allSettled(files.map((file) => environment.transformRequest(file)));
  const wallMs = performance.now() - started;
  const { user, system } = process.cpuUsage(processor);
  const codes = results.flatMap((result) =>
    result.status === 'fulfilled' && result.value ? [result.value.code] : [],
  );
  await vitest.close();
  rmSync(cacheDirectory, { recursive: true });
  return {
    modules: files.length,
    failed: files.length - codes.length,
    instrumented: codes.filter((code) => code.includes('/stock/plugin/switch.ts')).length,
    megabytes: codes.reduce((total, { length }) => total + length, 0) / 1e6,
    wallMs,
    processorMs: (user + system) / 1000,
  };
}

const medianAndRange = (values: readonly number[]): string => {
  const sorted = values.toSorted((left, right) => left - right).map((value) => Math.round(value));
  return `${sorted[sorted.length >> 1]} (${sorted[0]} to ${sorted.at(-1)})`;
};

const [root, instrumentedSource, rounds = '5', side] = process.argv.slice(2);
if (root === undefined || instrumentedSource === undefined) {
  throw new Error('usage: measure-stock-build.ts <project> <instrumented source> [rounds]');
}
if (side !== undefined) {
  console.log(JSON.stringify(await transformEachModule(root, instrumentedSource, side as Side)));
  process.exit();
}
const load = (): string => loadavg().map((value) => value.toFixed(1)).join(' ');
const measured = new Map<Side, Measurement[]>(sides.map((each) => [each, []]));
console.log(`load average before: ${load()}`);
for (let round = 0; round < Number(rounds); round += 1) {
  for (const [each, runs] of measured) {
    const output = execFileSync(
      process.execPath,
      [import.meta.filename, root, instrumentedSource, rounds, each],
      { encoding: 'utf8' },
    );
    runs.push(JSON.parse(output.trim().split('\n').at(-1)!) as Measurement);
  }
}
console.log(`load average after: ${load()}`);
for (const [each, runs] of measured) {
  const { modules, failed, instrumented, megabytes } = runs[0]!;
  console.log(
    `${each}: ${modules} modules, ${failed} failed, ${instrumented} instrumented, ${megabytes.toFixed(2)} MB`,
  );
  console.log(`  processor ms: ${medianAndRange(runs.map(({ processorMs }) => processorMs))}`);
  console.log(`  wall ms: ${medianAndRange(runs.map(({ wallMs }) => wallMs))}`);
}
