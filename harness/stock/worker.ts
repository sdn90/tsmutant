import { mkdtempSync, rmSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { parseArgs } from 'node:util';

import { readManifest } from '../build/manifest.ts';
import { required, serve } from '../serve.ts';
import { StockLane } from './lane.ts';

const { values } = parseArgs({
  options: {
    port: { type: 'string' },
    build: { type: 'string' },
    'instrumented-source': { type: 'string' },
  },
});
const { root, testFileSpecs } = readManifest(required(values.build, 'build'));
const instrumentedSource = required(values['instrumented-source'], 'instrumented-source');
const cacheDirectory = mkdtempSync(join(dirname(instrumentedSource), 'lane-'));

function endWithTestWorkers(): never {
  rmSync(cacheDirectory, { recursive: true, force: true, maxRetries: 3 });
  try {
    process.kill(-process.pid, 'SIGKILL');
  } finally {
    process.exit(0);
  }
}

process.chdir(root);
process.on('unhandledRejection', (error) => {
  process.stderr.write(`Unhandled rejection in the lane: ${String(error)}\n`);
});
const lane = new StockLane({
  root,
  testFiles: new Map(
    [...testFileSpecs].map(([id, { module, spec }]) => [
      id,
      { path: module.id, project: spec?.project },
    ]),
  ),
  instrumentedSource,
  cacheDirectory,
});
try {
  await serve(
    Number(required(values.port, 'port')),
    {
      start: () => lane.open(),
      baseline: (command) => lane.baseline(command),
      evidence: (command) => lane.evidence(command),
      evidenceBatch: (command) => lane.evidenceBatch(command),
      visit: (command) => lane.visit(command),
    },
    endWithTestWorkers,
  );
} catch (error) {
  process.stderr.write(`${error instanceof Error ? error.stack : String(error)}\n`);
  process.exit(1);
}
