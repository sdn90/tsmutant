import type { Dependency, Manifest } from '../build/manifest.ts';

const packagesOfTheHarness = new Set(['vitest', 'vite-plus/test']);
const packageLoaders = new Set(['module', 'node:module']);

const reachesPackages = (dependency: Dependency): boolean =>
  (dependency.kind === 'external' && !packagesOfTheHarness.has(dependency.specifier)) ||
  (dependency.kind === 'builtin' && packageLoaders.has(dependency.name));

export class PackageUsers {
  readonly #manifest: Manifest;
  readonly #setupFiles: readonly string[];
  readonly #known = new Map<number, boolean>();

  constructor(manifest: Manifest, setupFiles: readonly string[]) {
    this.#manifest = manifest;
    this.#setupFiles = setupFiles;
  }

  has(file: number): boolean {
    let isUser = this.#known.get(file);
    if (isUser === undefined) {
      isUser = this.#reachesPackages(file);
      this.#known.set(file, isUser);
    }
    return isUser;
  }

  #reachesPackages(file: number): boolean {
    const { modules, testFiles } = this.#manifest;
    const spec = testFiles.get(file);
    const found = new Set([...this.#setupFiles, ...(spec === undefined ? [] : [spec.id])]);
    for (const id of found) {
      for (const dependency of modules.get(id)?.dependencies ?? []) {
        if (dependency.kind === 'module') found.add(dependency.module);
        if (reachesPackages(dependency)) return true;
      }
    }
    return false;
  }
}
