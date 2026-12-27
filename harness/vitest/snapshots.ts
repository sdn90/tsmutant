import { basename, dirname, join } from 'node:path';

import type { SnapshotEnvironment } from '@vitest/snapshot/environment';

export function readOnlySnapshots(
  disk: SnapshotEnvironment,
): SnapshotEnvironment & { readonly prepareDirectory: (dirPath: string) => Promise<void> } {
  const files = new Map<string, Promise<string | null>>();
  const refuseWrite = async (path: string): Promise<never> => {
    throw new Error(`The harness does not write snapshots: ${path}`);
  };
  return {
    getVersion: () => disk.getVersion(),
    getHeader: () => disk.getHeader(),
    resolvePath: async (filepath) =>
      join(dirname(filepath), '__snapshots__', `${basename(filepath)}.snap`),
    resolveRawPath: (testPath, rawPath) => disk.resolveRawPath(testPath, rawPath),
    readSnapshotFile(path) {
      let file = files.get(path);
      if (file === undefined) {
        file = disk.readSnapshotFile(path);
        files.set(path, file);
      }
      return file;
    },
    prepareDirectory: refuseWrite,
    saveSnapshotFile: refuseWrite,
    removeSnapshotFile: refuseWrite,
  };
}
