import type { Manifest } from '../build/manifest.ts';
import type { SharedPackages } from './inputs.ts';

const packagesOfTheHarness = new Set(['vitest', 'vite-plus/test']);
const packageLoaders = new Set(['module', 'node:module']);

function packageNameOf(specifier: string): string {
  const parts = specifier.split('/');
  return specifier.startsWith('@') && parts.length >= 2
    ? `${parts[0]}/${parts[1]}`
    : parts[0]!;
}

export class PackageUsers {
  readonly #manifest: Manifest;
  readonly #setupFiles: readonly string[];
  readonly #known = new Map<number, SharedPackages>();

  constructor(manifest: Manifest, setupFiles: readonly string[]) {
    this.#manifest = manifest;
    this.#setupFiles = setupFiles;
  }

  of(file: number): SharedPackages {
    let packages = this.#known.get(file);
    if (packages === undefined) {
      packages = this.#packagesOf(file);
      this.#known.set(file, packages);
    }
    return packages;
  }

  #packagesOf(file: number): SharedPackages {
    const { modules, testFiles } = this.#manifest;
    const spec = testFiles.get(file);
    const found = new Set([...this.#setupFiles, ...(spec === undefined ? [] : [spec.id])]);
    const names = new Set<string>();
    for (const id of found) {
      for (const dependency of modules.get(id)?.dependencies ?? []) {
        if (dependency.kind === 'module') {
          found.add(dependency.module);
        } else if (dependency.kind === 'builtin' && packageLoaders.has(dependency.name)) {
          return 'all';
        } else if (
          dependency.kind === 'external' &&
          !packagesOfTheHarness.has(dependency.specifier)
        ) {
          names.add(packageNameOf(dependency.specifier));
        }
      }
    }
    return names.size === 0 ? 'none' : names;
  }
}
