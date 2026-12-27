import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';

export class MissingVitestError extends Error {}

export const vitestDirectory = (projectRoot: string): string => {
  try {
    return dirname(createRequire(join(projectRoot, 'package.json')).resolve('vitest/package.json'));
  } catch (error) {
    if (error instanceof Error && 'code' in error && error.code === 'MODULE_NOT_FOUND') {
      const hint = existsSync(join(projectRoot, 'node_modules'))
        ? 'Install vitest 4 or 5 in this project.'
        : 'No node_modules directory found. Install dependencies first (e.g. npm install or pnpm install).';
      throw new MissingVitestError(`vitest is not installed in ${projectRoot}. ${hint}`);
    }
    throw error;
  }
};
