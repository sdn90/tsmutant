import { lstatSync, readdirSync } from 'node:fs';
import { join, relative } from 'node:path';

const emptiedByConfigLoader = join('node_modules', '.vite-temp');

function pathsBelow(directory: string): string[] {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const path = join(directory, entry.name);
    return entry.isDirectory() ? [path, ...pathsBelow(path)] : [path];
  });
}

export const directoryState = (root: string): readonly string[] =>
  pathsBelow(root)
    .filter((path) => relative(root, path) !== emptiedByConfigLoader)
    .map((path) => {
      const { mtimeMs, size } = lstatSync(path);
      return `${relative(root, path)} ${mtimeMs} ${size}`;
    })
    .sort();
