import { readFileSync } from 'node:fs';
import { join } from 'node:path';

import { count, json, list, MalformedInput, object, positive, text } from '../parse.ts';

export type BuildKind = 'baseline' | 'mutant';

export type Dependency =
  | { readonly kind: 'module'; readonly specifier: string; readonly module: string }
  | { readonly kind: 'external'; readonly specifier: string; readonly path: string }
  | { readonly kind: 'builtin'; readonly specifier: string; readonly name: string }
  | { readonly kind: 'unsupported'; readonly specifier: string; readonly reason: string };

export interface ModuleEntry {
  readonly id: string;
  readonly buildFiles: Readonly<Record<BuildKind, string>>;
  readonly dependencies: readonly Dependency[];
}

export interface Manifest {
  readonly root: string;
  readonly modules: ReadonlyMap<string, ModuleEntry>;
  readonly testFiles: ReadonlyMap<number, ModuleEntry>;
  readonly highestMutant: number;
}

function parseDependency(value: unknown, path: string): Dependency {
  const dependency = object(value, path);
  const specifier = text(dependency['specifier'], `${path}.specifier`);
  if ('module' in dependency) {
    return { kind: 'module', specifier, module: text(dependency['module'], `${path}.module`) };
  }
  if ('external' in dependency) {
    return { kind: 'external', specifier, path: text(dependency['external'], `${path}.external`) };
  }
  if ('builtin' in dependency) {
    return { kind: 'builtin', specifier, name: text(dependency['builtin'], `${path}.builtin`) };
  }
  if ('unsupported' in dependency) {
    const reason = text(dependency['unsupported'], `${path}.unsupported`);
    return { kind: 'unsupported', specifier, reason };
  }
  throw new MalformedInput(`${path}: expected module, external, builtin or unsupported`);
}

export function parseManifest(source: string, directory: string): Manifest {
  const manifest = object(json(source, 'manifest'), 'manifest');
  const modules = new Map<string, ModuleEntry>();
  let highestMutant = 0;

  list(object)(manifest['modules'], 'modules').forEach((entry, index) => {
    const path = `modules[${index}]`;
    const id = text(entry['id'], `${path}.id`);
    if (entry['mutants'] !== null) {
      const mutants = object(entry['mutants'], `${path}.mutants`);
      const size = count(mutants['count'], `${path}.mutants.count`);
      if (size > 0) {
        const first = positive(mutants['first'], `${path}.mutants.first`);
        highestMutant = Math.max(highestMutant, first + size - 1);
      }
    }
    modules.set(id, {
      id,
      buildFiles: {
        baseline: join(directory, text(entry['baseline'], `${path}.baseline`)),
        mutant: join(directory, text(entry['mutant'], `${path}.mutant`)),
      },
      dependencies: list(parseDependency)(entry['dependencies'], `${path}.dependencies`),
    });
  });

  const knownModule = (id: string, path: string): ModuleEntry => {
    const entry = modules.get(id);
    if (entry === undefined) throw new MalformedInput(`${path}: no module entry for ${id}`);
    return entry;
  };
  for (const { id, dependencies } of modules.values()) {
    for (const dependency of dependencies) {
      if (dependency.kind === 'module') knownModule(dependency.module, id);
    }
  }

  const testFiles = new Map(
    list(object)(manifest['testFiles'], 'testFiles').map((file, index) => {
      const path = `testFiles[${index}]`;
      return [
        count(file['id'], `${path}.id`),
        knownModule(text(file['module'], `${path}.module`), path),
      ];
    }),
  );
  return { root: text(manifest['root'], 'root'), modules, testFiles, highestMutant };
}

export const readManifest = (directory: string): Manifest =>
  parseManifest(readFileSync(join(directory, 'manifest.json'), 'utf8'), directory);
