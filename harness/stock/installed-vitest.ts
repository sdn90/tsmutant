import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

import { json, object, text } from '../parse.ts';
import { vitestDirectory } from '../vitest/location.ts';

type Vite = typeof import('vite');

export interface InstalledVitest {
  readonly majorVersion: number;
  readonly loadVite: () => Promise<Vite>;
}

export function installedVitest(projectRoot: string): InstalledVitest {
  const path = join(vitestDirectory(projectRoot), 'package.json');
  const { version } = object(json(readFileSync(path, 'utf8'), path), path);
  return {
    majorVersion: Number.parseInt(text(version, `${path}.version`), 10),
    loadVite: () => import(pathToFileURL(createRequire(path).resolve('vite')).href),
  };
}
