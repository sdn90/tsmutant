import { existsSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';

export class MissingVitestError extends Error {}

function isModuleNotFound(error: unknown): boolean {
  return error instanceof Error && 'code' in error && error.code === 'MODULE_NOT_FOUND';
}

export const vitestDirectory = (projectRoot: string): string => {
  const projectRequire = createRequire(join(projectRoot, 'package.json'));
  try {
    return dirname(projectRequire.resolve('vitest/package.json'));
  } catch (error) {
    if (!isModuleNotFound(error)) throw error;
  }
  try {
    const vitePlusPkg = projectRequire.resolve('vite-plus/package.json');
    return dirname(createRequire(vitePlusPkg).resolve('vitest/package.json'));
  } catch (error) {
    if (!isModuleNotFound(error)) throw error;
    const hint = existsSync(join(projectRoot, 'node_modules'))
      ? 'Install vitest 4 or 5 (or vite-plus) in this project.'
      : 'No node_modules directory found. Install dependencies first (e.g. npm install or pnpm install).';
    throw new MissingVitestError(`vitest is not installed in ${projectRoot}. ${hint}`);
  }
};
