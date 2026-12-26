import { deepEqual, equal, ok } from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, relative } from 'node:path';
import { test } from 'node:test';
import type { TestContext } from 'node:test';

import { readManifest } from '../build/manifest.ts';
import { developmentBuild, tsmutantBuild, prepareCorpus } from '../dev/corpus.ts';
import type { Corpus, CorpusBuild } from '../dev/corpus.ts';
import { directoryState } from '../dev/directory-state.ts';
import { runStockPath } from '../dev/stock-path-run.ts';
import { readStockResults } from '../dev/stock-results.ts';
import type { StockResults } from '../dev/stock-results.ts';
import { WorkerClient } from '../dev/worker-client.ts';

const source = process.env['TSMUTANT_CORPUS'];
const binary = process.env['TSMUTANT_BINARY'];
const workerCount = 6;
const corpusProject = source === undefined ? undefined : prepareCorpus(source);

const printedByAnotherPrinter = {
  file: 'src/util/serialize.spec.ts',
  test: 'serialize > functions > should collapse newlines and surrounding whitespace in the source',
};
const needsADom = ['src/object/cloneDeep.dom.spec.ts', 'src/predicate/isBrowser.spec.ts'];
const replacesBuffer = ['src/compat/predicate/isBuffer.spec.ts', 'src/predicate/isBuffer.spec.ts'];

const resultLines = (results: StockResults): readonly string[] =>
  [...results].flatMap(([file, tests]) =>
    [...tests].map(([name, outcome]) => `${file}: ${name}: ${outcome}`),
  );

function differences(expected: readonly string[], actual: readonly string[]): readonly string[] {
  const missing = new Set(expected).difference(new Set(actual));
  const added = new Set(actual).difference(new Set(expected));
  return [...[...missing].map((line) => `- ${line}`), ...[...added].map((line) => `+ ${line}`)];
}

async function compareWithStock(
  context: TestContext,
  corpus: Corpus,
  build: CorpusBuild,
): Promise<void> {
  const stock = readStockResults(corpus.root, corpus.stockReport);
  const pending = [...readManifest(build.directory).testFiles].filter(([, { id }]) =>
    stock.has(relative(corpus.root, id)),
  );
  const unsupported: string[] = [];
  const dirty: string[] = [];
  const differences: object[] = [];
  const detected: string[] = [];
  let sameTests = 0;

  const work = async (): Promise<void> => {
    const client = await WorkerClient.start(build.directory, corpus.settings);
    context.after(() => client.stop());
    for (let next = pending.shift(); next !== undefined; next = pending.shift()) {
      const [file, { id }] = next;
      const path = relative(corpus.root, id);
      const expected = new Map(stock.get(path));
      const baseline = await client.baseline(file);
      if (baseline.process.kind === 'dirty') dirty.push(path);
      if (baseline.outcome.kind === 'unsupported') {
        unsupported.push(path);
        continue;
      }
      deepEqual(baseline.outcome.fileErrors, [], path);
      for (const result of baseline.outcome.tests) {
        if (expected.get(result.id) === result.outcome) sameTests += 1;
        else differences.push({ file: path, test: result.id });
        expected.delete(result.id);
      }
      deepEqual([...expected.keys()], [], `${path} misses tests`);

      const { outcome } = await client.evidence({
        file,
        mutant: build.mutantWithoutEffectOn(id),
        selection: { kind: 'whole' },
        knownFailing: [],
        stepBudget: { outsideTests: Number.MAX_SAFE_INTEGER, tests: {} },
        timerBudget: { outsideTests: Number.MAX_SAFE_INTEGER, tests: {} },
        wallClockLimitMs: 30_000,
      });
      if (outcome.kind !== 'passed') detected.push(path);
    }
  };
  await Promise.all(Array.from({ length: workerCount }, work));

  const stockTests = [...stock.values()].reduce((total, tests) => total + tests.size, 0);
  const testsWithADom = needsADom.reduce((total, path) => total + stock.get(path)!.size, 0);
  context.diagnostic(
    `${sameTests} of ${stockTests} tests equal stock vitest, ${testsWithADom} need a DOM`,
  );
  deepEqual(unsupported.toSorted(), needsADom);
  deepEqual(differences, [printedByAnotherPrinter]);
  deepEqual(sameTests, stockTests - testsWithADom - differences.length);
  deepEqual(detected, [printedByAnotherPrinter.file]);
  deepEqual(dirty.toSorted(), replacesBuffer);
}

test(
  'each corpus test gives the stock vitest result',
  { skip: source === undefined && 'TSMUTANT_CORPUS is not set' },
  async (context) => {
    ok(corpusProject !== undefined);
    const corpus = await corpusProject;
    await context.test('from a development build', (inner) =>
      compareWithStock(inner, corpus, developmentBuild(corpus)),
    );
    await context.test(
      'from an tsmutant build',
      { skip: binary === undefined && 'TSMUTANT_BINARY is not set' },
      (inner) => compareWithStock(inner, corpus, tsmutantBuild(corpus, binary!)),
    );
  },
);

test(
  'stock vitest gives the same corpus results with the instrumented source',
  {
    skip:
      (source === undefined && 'TSMUTANT_CORPUS is not set') ||
      (binary === undefined && 'TSMUTANT_BINARY is not set'),
  },
  async (context) => {
    ok(corpusProject !== undefined);
    const { root } = await corpusProject;
    const directory = mkdtempSync(join(tmpdir(), 'tsmutant-corpus-'));
    context.after(() => rmSync(directory, { recursive: true }));
    const instrumentedSource = join(directory, 'instrumented');
    execFileSync(binary!, ['instrument', root, `--out=${instrumentedSource}`]);
    const before = directoryState(root);
    const run = (build: 'none' | 'baseline' | 'mutant'): ReturnType<typeof runStockPath> =>
      runStockPath({
        root,
        directory: 'src',
        build,
        instrumentedSource,
        cacheDirectory: join(directory, `${build}-cache`),
        output: join(directory, `${build}.json`),
      });
    const stock = await run('none');
    equal(stock.error, null);
    const tests = [...stock.results.values()].reduce((total, { size }) => total + size, 0);
    context.diagnostic(`stock vitest runs ${tests} tests in ${stock.results.size} files`);
    ok(tests > 5000);
    for (const build of ['baseline', 'mutant'] as const) {
      const instrumented = await run(build);
      equal(instrumented.error, null);
      deepEqual(instrumented.failures, stock.failures);
      deepEqual(
        differences(resultLines(stock.results), resultLines(instrumented.results)),
        [],
        `the ${build} build`,
      );
    }
    deepEqual(differences(before, directoryState(root)), []);
  },
);
