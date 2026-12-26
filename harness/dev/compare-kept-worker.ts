import { randomInt } from 'node:crypto';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { readFileSync } from 'node:fs';
import { join, relative } from 'node:path';
import { isDeepStrictEqual } from 'node:util';

import { observe, openKeptLane, openLane } from '../tests/kept-vitest.ts';

interface Difference {
  readonly spec: string;
  readonly run: number;
  readonly before: readonly string[];
  readonly inNew: unknown;
  readonly inKept: unknown;
  readonly newWorkerRunsUntilEqual: number | undefined;
}

interface LaneReport {
  readonly runs: number;
  readonly tests: number;
  readonly keptWorkerRuns: number;
  readonly differences: readonly Difference[];
  readonly newWorkerReasons: readonly string[];
  readonly specs: Readonly<Record<string, { stockMs: number[]; keptMs: number[] }>>;
}

const features = {
  'vi.mock': /\bvi\.mock\(/,
  'vi.hoisted': /\bvi\.hoisted\(/,
  'Testing Library': /@testing-library\/react/,
  MSW: /from ["']msw["']|#\/mocks\//,
  'fake timers': /useFakeTimers/,
  'node environment': /@vitest-environment node/,
} as const;

const root = process.env['TSMUTANT_CORPUS'];
if (root === undefined) throw new Error('Set TSMUTANT_CORPUS');

function shuffled<T>(items: readonly T[]): T[] {
  const result = [...items];
  for (let index = result.length - 1; index > 0; index--) {
    const other = randomInt(index + 1);
    [result[index], result[other]] = [result[other]!, result[index]!];
  }
  return result;
}

async function compareLane(specs: readonly string[], repeats: number): Promise<LaneReport> {
  const closing: (() => unknown)[] = [];
  const context = { after: (close: () => unknown) => void closing.push(close) };
  const stock = await openLane(context, { root: root! });
  const kept = await openKeptLane(context, { root: root! });
  const times: Record<string, { stockMs: number[]; keptMs: number[] }> = {};
  const differences: Difference[] = [];
  const order: string[] = [];
  let tests = 0;
  let keptWorkerRuns = 0;
  for (let repeat = 1; repeat <= repeats; repeat++) {
    for (const spec of shuffled(specs)) {
      const time = (times[spec] ??= { stockMs: [], keptMs: [] });
      let before = performance.now();
      const inNew = observe(await stock.run(spec));
      time.stockMs.push(Math.round(performance.now() - before));
      before = performance.now();
      const inKept = observe(await kept.run(spec));
      time.keptMs.push(Math.round(performance.now() - before));
      if (kept.worker.runsOfWorker > 1) keptWorkerRuns += 1;
      tests += (Reflect.get(inNew, 'tests') as readonly unknown[] | undefined)?.length ?? 0;
      if (!isDeepStrictEqual(inKept, inNew)) {
        let newWorkerRunsUntilEqual: number | undefined;
        for (let again = 1; again <= 40 && newWorkerRunsUntilEqual === undefined; again++) {
          if (isDeepStrictEqual(observe(await stock.run(spec)), inKept)) {
            newWorkerRunsUntilEqual = again;
          }
        }
        const before = order.slice(-3);
        differences.push({ spec, run: repeat, before, inNew, inKept, newWorkerRunsUntilEqual });
      }
      order.push(spec);
    }
  }
  const { newWorkerReasons } = kept.worker;
  for (const close of closing) await close();
  return {
    runs: order.length,
    tests,
    keptWorkerRuns,
    differences,
    newWorkerReasons,
    specs: times,
  };
}

async function spawnLane(specs: readonly string[], repeats: number): Promise<LaneReport> {
  const input = JSON.stringify({ specs, repeats });
  const child = spawn(process.execPath, [import.meta.filename, 'lane', input], {
    cwd: root!,
    env: { ...process.env, VITEST: 'true', TEST: 'true', NODE_ENV: 'test' },
    stdio: ['ignore', 'ignore', 'inherit', 'ipc'],
  });
  const [report] = await Promise.race([
    once(child, 'message'),
    once(child, 'exit').then(([code]) => Promise.reject(new Error(`A lane ended with ${code}`))),
  ]);
  return report as LaneReport;
}

async function listSpecs(): Promise<string[]> {
  const context = { after: (close: () => unknown) => void closing.push(close) };
  const closing: (() => unknown)[] = [];
  const { project } = await openLane(context, { root: root! });
  const specifications = await project.vitest.globTestSpecifications();
  for (const close of closing) await close();
  return specifications.map(({ moduleId }) => relative(root!, moduleId));
}

const featuresOf = (spec: string): string[] => {
  const source = readFileSync(join(root, spec), 'utf8');
  return Object.entries(features).flatMap(([name, use]) => (use.test(source) ? [name] : []));
};

function sample(specs: readonly string[], size: number): string[] {
  const groups = [...Object.keys(features), 'none'].map((feature) =>
    shuffled(
      specs.filter((spec) => {
        const found = featuresOf(spec);
        return feature === 'none' ? found.length === 0 : found.includes(feature);
      }),
    ),
  );
  const picked = new Set<string>();
  while (picked.size < Math.min(size, specs.length)) {
    for (const group of groups) {
      const next = group.pop();
      if (next !== undefined && picked.size < size) picked.add(next);
    }
  }
  return [...picked];
}

const [mode, ...input] = process.argv.slice(2);
if (mode === 'lane') {
  const { specs, repeats } = JSON.parse(input[0]!);
  process.send!(await compareLane(specs, repeats), () => process.exit());
} else {
  process.chdir(root);
  Object.assign(process.env, { VITEST: 'true', TEST: 'true', NODE_ENV: 'test' });
  const [lanes, repeats, size] = [mode ?? 4, input[0] ?? 3, input[1] ?? 40].map(Number);
  const named = input.slice(2);
  const specs = named.length > 0 ? named : sample(await listSpecs(), size!);
  const reports = await Promise.all(
    Array.from({ length: lanes! }, (_, lane) =>
      spawnLane(
        specs.filter((_, index) => index % lanes! === lane),
        repeats!,
      ),
    ),
  );
  const total = (read: (report: LaneReport) => number): number =>
    reports.reduce((sum, report) => sum + read(report), 0);
  for (const [spec, { stockMs, keptMs }] of reports.flatMap(({ specs }) => Object.entries(specs))) {
    console.log(
      `${spec} | ${featuresOf(spec).join(', ')} | stock ${stockMs.join(' ')} | kept ${keptMs.join(' ')}`,
    );
  }
  console.log(
    `${specs.length} files, ${total(({ runs }) => runs)} runs, ${total(({ tests }) => tests)} test results, ${total((report) => report.keptWorkerRuns)} runs in a used worker`,
  );
  for (const { newWorkerReasons } of reports) console.log('new worker:', newWorkerReasons);
  const differences = reports.flatMap((report) => report.differences);
  console.log(`${differences.length} differences`);
  for (const difference of differences) console.log(JSON.stringify(difference));
  process.exit();
}
