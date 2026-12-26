import type { SnapshotEnvironment } from '@vitest/snapshot/environment';

export function readOnlySnapshots(disk: SnapshotEnvironment): SnapshotEnvironment {
  const files = new Map<string, Promise<string | null>>();
  const refuseWrite = async (path: string): Promise<never> => {
    throw new Error(`The harness does not write snapshots: ${path}`);
  };
  return {
    getVersion: () => disk.getVersion(),
    getHeader: () => disk.getHeader(),
    resolvePath: (path) => disk.resolvePath(path),
    resolveRawPath: (testPath, rawPath) => disk.resolveRawPath(testPath, rawPath),
    readSnapshotFile(path) {
      let file = files.get(path);
      if (file === undefined) {
        file = disk.readSnapshotFile(path);
        files.set(path, file);
      }
      return file;
    },
    saveSnapshotFile: refuseWrite,
    removeSnapshotFile: refuseWrite,
  };
}
