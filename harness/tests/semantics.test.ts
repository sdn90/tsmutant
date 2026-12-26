import { deepEqual } from 'node:assert/strict';
import { cpSync, mkdtempSync, readFileSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';

import { buildProject } from '../dev/build-project.ts';
import { readStockResults, runStockVitest } from '../dev/stock-results.ts';
import { WorkerClient } from '../dev/worker-client.ts';
import { resolveProjectSettings } from '../settings/vitest-config.ts';

const specs = ['src/only.spec.ts', 'src/surface.spec.ts', 'src/timers.spec.ts'];

const eventsBySpec = (trace: string): Partial<Record<string, string[]>> =>
  Object.groupBy(readFileSync(trace, 'utf8').split('\n'), (event) =>
    event.startsWith('timers ') ? 'timers' : 'surface',
  );

for (const allowOnly of [true, false]) {
  test(`the harness and stock vitest agree, allowOnly ${allowOnly}`, async (context) => {
    const root = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-semantics-')));
    symlinkSync(join(import.meta.dirname, '../node_modules'), join(root, 'node_modules'));
    cpSync(join(import.meta.dirname, 'semantics'), join(root, 'src'), { recursive: true });
    writeFileSync(join(root, 'package.json'), '{ "type": "module" }');
    const stockTrace = join(root, 'stock.txt');
    const harnessTrace = join(root, 'harness.txt');
    const report = join(root, 'stock.json');

    runStockVitest(root, 'src', report, { allowOnly, environment: { TRACE_FILE: stockTrace } });
    const stock = readStockResults(root, report);

    buildProject(root, 'src/*.spec.ts', join(root, 'build'));
    const settings = await resolveProjectSettings(root);
    const runnerConfig = { ...settings.runnerConfig, allowOnly };
    const env = { TRACE_FILE: harnessTrace };
    writeFileSync(join(root, 'settings.json'), JSON.stringify({ ...settings, env, runnerConfig }));
    const client = await WorkerClient.start(join(root, 'build'), join(root, 'settings.json'));
    context.after(async () => {
      await client.stop();
      rmSync(root, { recursive: true });
    });

    for (const [file, path] of specs.entries()) {
      const { outcome } = await client.baseline(file);
      const results =
        outcome.kind === 'completed'
          ? outcome.tests.map((result) => [result.id, result.outcome])
          : outcome;
      deepEqual(results, [...stock.get(path)!]);
    }
    deepEqual(eventsBySpec(harnessTrace), eventsBySpec(stockTrace));
  });
}
