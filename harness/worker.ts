import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseArgs } from 'node:util';

import { readManifest } from './build/manifest.ts';
import { PackageUsers } from './observe/package-users.ts';
import {
  installInputObserver,
  startObservingInputs,
  takeObservedInputs,
} from './observe/inputs.ts';
import type { ObservedInputs } from './protocol.ts';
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
const build = required(values.build, 'build');
const manifest = readManifest(build);
const settings = parseProjectSettings(readFileSync(required(values.settings, 'settings'), 'utf8'));

process.chdir(manifest.root);
process.exit = (code = process.exitCode ?? 0): never => {
  throw new Error(`process.exit unexpectedly called with "${code}"`);
};

installInputObserver({ projectRoot: manifest.root, ignoredDirs: [join(build, 'modules')] });
const { Harness } = await import('./harness.ts');
const harness = new Harness(manifest, settings);
const packageUsers = new PackageUsers(manifest, settings.setupFiles);

async function observed<Reply extends object>(
  file: number,
  run: () => Promise<Reply>,
): Promise<Reply & { readonly observed: ObservedInputs }> {
  startObservingInputs(packageUsers.has(file) ? 'used' : 'unused');
  const reply = await run();
  return { ...reply, observed: takeObservedInputs() };
}

try {
  await serve(Number(required(values.port, 'port')), {
    async start() {
      if (settings.unsupported.length > 0) return;
      const { session } = await harness.surroundings();
      process.on('uncaughtException', session.noteUnhandledError);
      process.on('unhandledRejection', session.noteUnhandledError);
    },
    baseline: (command) => observed(command.file, () => harness.baseline(command)),
    evidence: (command) => observed(command.file, () => harness.evidence(command)),
  });
  exit(0);
} catch (error) {
  process.stderr.write(`${error instanceof Error ? error.stack : String(error)}\n`);
  exit(1);
}
