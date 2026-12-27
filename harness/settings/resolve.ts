import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { MissingVitestError } from '../vitest/location.ts';
import { machine } from './machine.ts';
import { resolveProjectSettings } from './vitest-config.ts';

const [root, output] = process.argv.slice(2);
if (root === undefined || output === undefined) {
  throw new Error('Usage: node settings/resolve.ts <project directory> <output file>');
}
try {
  const settings = await resolveProjectSettings(resolve(root));
  writeFileSync(output, JSON.stringify({ ...settings, machine: machine() }));
  process.exit();
} catch (error) {
  if (error instanceof MissingVitestError) {
    process.stderr.write(`${error.message}\n`);
    process.exit(1);
  }
  throw error;
}
