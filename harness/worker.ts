import { readFileSync } from 'node:fs';
import { parseArgs } from 'node:util';

import { readManifest } from './build/manifest.ts';
import { Harness } from './harness.ts';
import { required, serve } from './serve.ts';
import { parseProjectSettings } from './settings/project-settings.ts';

const exit = process.exit.bind(process);

const { values } = parseArgs({
  options: {
    port: { type: 'string' },
    build: { type: 'string' },
    settings: { type: 'string' },
  },
});
const manifest = readManifest(required(values.build, 'build'));
const settings = parseProjectSettings(readFileSync(required(values.settings, 'settings'), 'utf8'));

process.chdir(manifest.root);
process.exit = (code = process.exitCode ?? 0): never => {
  throw new Error(`process.exit unexpectedly called with "${code}"`);
};

const harness = new Harness(manifest, settings);
try {
  await serve(Number(required(values.port, 'port')), {
    async start() {
      if (settings.unsupported.length > 0) return;
      const { session } = await harness.surroundings();
      process.on('uncaughtException', session.noteUnhandledError);
      process.on('unhandledRejection', session.noteUnhandledError);
    },
    baseline: (command) => harness.baseline(command),
    evidence: (command) => harness.evidence(command),
  });
  exit(0);
} catch (error) {
  process.stderr.write(`${error instanceof Error ? error.stack : String(error)}\n`);
  exit(1);
}
