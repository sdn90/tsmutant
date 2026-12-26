import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { join } from 'node:path';
import { loadavg } from 'node:os';

import type { InlineConfig } from 'vitest/node';

import type { SpecRun } from '../stock/pool/spec-run.ts';
import { fixtureRoot, openKeptLane, openLane } from '../tests/kept-vitest.ts';
import type { PoolName } from '../tests/kept-vitest.ts';

type Subject = 'package' | 'page fixture' | 'page corpus';

interface Lane {
  readonly subject: Subject;
  readonly pool: PoolName;
  readonly isKept: boolean;
  readonly spec: string;
  readonly runs: number;
  readonly warmUpRuns: number;
  readonly maxRuns?: number;
}

interface Phases {
  readonly environment: number;
  readonly setupFiles: number;
  readonly imports: number;
  readonly tests: number;
}

interface LaneResult {
  readonly times: readonly number[];
  readonly phases: readonly Phases[];
  readonly workersMb: number;
  readonly memoryMb: readonly number[];
  readonly startMs: number;
  readonly tests: number;
  readonly modules: number;
  readonly unequalRuns: number;
}

function corpusRoot(): string {
  const root = process.env['TSMUTANT_CORPUS'];
  if (root === undefined) throw new Error('Set TSMUTANT_CORPUS');
  return root;
}

const root = corpusRoot();
const small = 'src/array/chunk.spec.ts';
const wide = 'src/compat/string/template.spec.ts';
const setupFiles = [join(import.meta.dirname, '../tests/kept-worker/report-memory.ts')];

const laneSettings = (subject: Subject, pool: PoolName): InlineConfig => {
  switch (subject) {
    case 'package':
      return { root, pool, setupFiles };
    case 'page fixture':
      return { root: fixtureRoot, pool, environment: 'jsdom', globals: true };
    case 'page corpus':
      return { root, pool };
  }
};

function childProcessesMb(): number {
  const lines = execFileSync('ps', ['-axo', 'ppid=,rss='], { encoding: 'utf8' }).split('\n');
  const sizes = lines
    .map((line) => line.trim().split(/\s+/).map(Number))
    .filter(([parent]) => parent === process.pid)
    .map(([, kilobytes]) => kilobytes! / 1024);
  return Math.round(Math.max(0, ...sizes));
}

const at = (values: readonly number[], share: number): number =>
  values.toSorted((left, right) => left - right)[Math.floor(share * (values.length - 1))]!;

const range = (values: readonly number[]): string =>
  `${at(values, 0.5).toFixed(1)} (${at(values, 0).toFixed(1)} to ${at(values, 1).toFixed(1)})`;

function passedTests(run: SpecRun): number {
  if (run.kind !== 'finished' || run.unhandledErrors.length > 0) return 0;
  return [...run.testModule.children.allTests('passed')].length;
}

async function measureLane(measured: Lane): Promise<LaneResult> {
  const { subject, pool, isKept, spec, warmUpRuns, runs, maxRuns } = measured;
  const closing: (() => unknown)[] = [];
  const context = { after: (close: () => unknown) => void closing.push(close) };
  const settings = laneSettings(subject, pool);
  const lane = isKept
    ? await openKeptLane(context, settings, maxRuns === undefined ? {} : { maxRuns })
    : await openLane(context, settings);
  const started = performance.now();
  const tests = passedTests(await lane.run(spec));
  const startMs = performance.now() - started;
  if (tests === 0) throw new Error(`${spec} has no passed test`);
  for (let run = 0; run < warmUpRuns; run++) await lane.run(spec);
  const times: number[] = [];
  const memoryMb: number[] = [];
  const phases: Phases[] = [];
  let unequalRuns = 0;
  for (let run = 0; run < runs; run++) {
    const before = performance.now();
    const result = await lane.run(spec);
    times.push(performance.now() - before);
    if (passedTests(result) !== tests) unequalRuns += 1;
    if (result.kind === 'finished') {
      memoryMb.push(Number(Reflect.get(result.testModule.meta(), 'rssMb')));
      const durations = result.testModule.diagnostic();
      phases.push({
        environment: durations.environmentSetupDuration,
        setupFiles: durations.setupDuration,
        imports: durations.collectDuration,
        tests: durations.duration,
      });
    }
  }
  const workersMb = childProcessesMb();
  const { idToModuleMap } = (
    subject === 'package'
      ? lane.project.vite.environments['ssr']!
      : lane.project.vite.environments['client']!
  ).moduleGraph;
  const sources = join(settings.root!, 'src');
  const modules = [...idToModuleMap.keys()].filter((id) => id.startsWith(sources)).length;
  for (const close of closing) await close();
  return { times, phases, workersMb, memoryMb, startMs, tests, modules, unequalRuns };
}

async function spawnLane(lane: Lane): Promise<LaneResult> {
  const child = spawn(process.execPath, [import.meta.filename, 'lane', JSON.stringify(lane)], {
    ...(lane.subject === 'page corpus' && {
      cwd: root,
      env: { ...process.env, VITEST: 'true', TEST: 'true', NODE_ENV: 'test' },
    }),
    stdio: ['ignore', 'inherit', 'inherit', 'ipc'],
  });
  const [result] = await Promise.race([
    once(child, 'message'),
    once(child, 'exit').then(([code]) => Promise.reject(new Error(`A lane ended with ${code}`))),
  ]);
  return result as LaneResult;
}

async function measureCost(rounds: number): Promise<void> {
  const cases = [small, wide].flatMap((spec) =>
    (['forks', 'threads'] as const).flatMap((pool) =>
      [false, true].flatMap((isKept) => [1, 4].map((lanes) => ({ spec, pool, isKept, lanes }))),
    ),
  );
  const results = cases.map((): LaneResult[] => []);
  const loads = cases.map((): number[] => []);
  for (let round = 0; round < rounds; round++) {
    for (const [index, { lanes, ...lane }] of cases.entries()) {
      loads[index]!.push(loadavg()[0]!);
      const counts = lane.isKept ? { runs: 100, warmUpRuns: 50 } : { runs: 20, warmUpRuns: 5 };
      const measured = await Promise.all(
        Array.from({ length: lanes }, () => spawnLane({ subject: 'package', ...lane, ...counts })),
      );
      results[index]!.push(...measured);
    }
  }
  console.log(
    '| spec | pool | worker | lanes | runs | median (range) ms | lane medians | unequal | modules | load |',
  );
  for (const [index, { spec, pool, isKept, lanes }] of cases.entries()) {
    const measured = results[index]!;
    const times = measured.flatMap((result) => result.times);
    const unequal = measured.reduce((total, result) => total + result.unequalRuns, 0);
    console.log(
      `| ${spec} | ${pool} | ${isKept ? 'kept' : 'stock'} | ${lanes} | ${times.length} | ${range(times)} | ${range(measured.map((result) => at(result.times, 0.5)))} | ${unequal} | ${measured[0]!.modules} | ${range(loads[index]!)} |`,
    );
  }
}

async function measureGrowth(runs: number): Promise<void> {
  for (const spec of [small, wide]) {
    for (const maxRuns of [250, 500, 1000, Number.MAX_SAFE_INTEGER]) {
      const { times, memoryMb, unequalRuns } = await spawnLane({
        subject: 'package',
        warmUpRuns: 50,
        pool: 'forks',
        isKept: true,
        spec,
        runs,
        maxRuns,
      });
      const steps = Array.from({ length: runs / 500 }, (_, step) => (step + 1) * 500);
      const mean = times.reduce((total, time) => total + time, 0) / times.length;
      console.log(
        `${spec}, new worker each ${maxRuns} runs: mean ${mean.toFixed(2)} ms, at most ${Math.max(...memoryMb)} MB, unequal ${unequalRuns}; ` +
          steps
            .map(
              (end) =>
                `to run ${end}: ${at(times.slice(end - 500, end), 0.5).toFixed(1)} ms ${memoryMb[end - 1]} MB`,
            )
            .join(', '),
      );
    }
  }
}

const pageSpecs: readonly Pick<Lane, 'subject' | 'spec'>[] = [
  { subject: 'page fixture', spec: 'jsdom-react.spec.ts' },
  { subject: 'page corpus', spec: '__tests__/components/shared/buttons/back-nav-button.test.tsx' },
  { subject: 'page corpus', spec: '__tests__/routes/root-layout.test.tsx' },
];

async function measurePages(rounds: number): Promise<void> {
  const cases = pageSpecs.flatMap((subject) =>
    [false, true].flatMap((isKept) => [1, 4].map((lanes) => ({ ...subject, isKept, lanes }))),
  );
  const results = cases.map((): LaneResult[] => []);
  const loads = cases.map((): number[] => []);
  for (let round = 0; round < rounds; round++) {
    for (const [index, { lanes, ...lane }] of cases.entries()) {
      loads[index]!.push(loadavg()[0]!);
      const counts = lane.isKept ? { runs: 20, warmUpRuns: 10 } : { runs: 5, warmUpRuns: 2 };
      const measured = await Promise.all(
        Array.from({ length: lanes }, () => spawnLane({ pool: 'forks', ...lane, ...counts })),
      );
      results[index]!.push(...measured);
    }
  }
  console.log(
    '| spec | worker | lanes | runs | median (range) ms | environment | setup files | imports | tests | unequal | modules | worker MB | load |',
  );
  for (const [index, { spec, isKept, lanes }] of cases.entries()) {
    const measured = results[index]!;
    const times = measured.flatMap((result) => result.times);
    const phase = (name: keyof Phases): string =>
      at(
        measured.flatMap((result) => result.phases.map((phases) => phases[name])),
        0.5,
      ).toFixed(1);
    const unequal = measured.reduce((total, result) => total + result.unequalRuns, 0);
    const memory = isKept ? range(measured.map(({ workersMb }) => workersMb)) : '';
    console.log(
      `| ${spec} | ${isKept ? 'kept' : 'stock'} | ${lanes} | ${times.length} | ${range(times)} | ${phase('environment')} | ${phase('setupFiles')} | ${phase('imports')} | ${phase('tests')} | ${unequal} | ${measured[0]!.modules} | ${memory} | ${range(loads[index]!)} |`,
    );
  }
}

async function measurePageGrowth(): Promise<void> {
  const measured = await Promise.all(
    pageSpecs.map(async (subject) => {
      const results: LaneResult[] = [];
      for (const runs of [50, 250]) {
        results.push(
          await spawnLane({ pool: 'forks', isKept: true, ...subject, warmUpRuns: 0, runs }),
        );
      }
      return { ...subject, results };
    }),
  );
  for (const { spec, results } of measured) {
    for (const { times, workersMb, unequalRuns } of results) {
      console.log(
        `${spec}: after ${times.length} runs ${workersMb} MB, first 50 runs ${at(times.slice(0, 50), 0.5).toFixed(1)} ms, last 50 runs ${at(times.slice(-50), 0.5).toFixed(1)} ms, unequal ${unequalRuns}`,
      );
    }
  }
}

const [mode, argument] = process.argv.slice(2);
if (mode === 'lane') {
  process.send!(await measureLane(JSON.parse(argument!)), () => process.exit());
} else if (mode === 'growth') await measureGrowth(Number(argument ?? 2000));
else if (mode === 'pages') await measurePages(Number(argument ?? 5));
else if (mode === 'page-growth') await measurePageGrowth();
else await measureCost(Number(argument ?? 5));
