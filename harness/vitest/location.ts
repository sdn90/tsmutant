import { createRequire } from 'node:module';
import { dirname, join } from 'node:path';

export const vitestDirectory = (projectRoot: string): string =>
  dirname(createRequire(join(projectRoot, 'package.json')).resolve('vitest/package.json'));
