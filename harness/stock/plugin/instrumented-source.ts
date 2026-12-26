import { readFileSync, realpathSync, statSync } from 'node:fs';
import { isAbsolute, join } from 'node:path';

import type { BuildKind } from '../../build/manifest.ts';
import { json, list, object, positive, text } from '../../parse.ts';

interface ModuleFiles {
  readonly code: string;
  readonly map: string;
}

export interface InstrumentedModule {
  readonly kind: 'instrumented';
  readonly id: string;
  readonly files: ModuleFiles;
}

export interface UnparsedModule {
  readonly kind: 'unparsed';
  readonly id: string;
}

export type ProjectModule = InstrumentedModule | UnparsedModule;

export interface SourceMap {
  readonly version: 3;
  readonly mappings: string;
  readonly names: string[];
  readonly sources: string[];
  readonly sourcesContent: string[];
}

export interface InstrumentedText {
  readonly code: string;
  readonly map: SourceMap;
  readonly original: string;
}

const queryOfOtherContent = /[?&](?:raw|url|worker|sharedworker)(?:[&=]|$)/;

function parseSourceMap(source: string, path: string): SourceMap {
  const map = object(json(source, path), path);
  const texts = (field: string): string[] => [...list(text)(map[field], `${path}.${field}`)];
  return {
    version: 3,
    mappings: text(map['mappings'], `${path}.mappings`),
    names: texts('names'),
    sources: texts('sources'),
    sourcesContent: texts('sourcesContent'),
  };
}

export class InstrumentedSource {
  readonly build: BuildKind;
  readonly highestMutant: number;
  readonly #modules: ReadonlyMap<string, ProjectModule>;
  readonly #realPaths = new Map<string, string | undefined>();

  constructor(source: string, directory: string, build: BuildKind) {
    const manifest = object(json(source, 'manifest'), 'manifest');
    const modules = new Map<string, ProjectModule>();
    list(object)(manifest['modules'], 'modules').forEach((entry, index) => {
      const path = `modules[${index}]`;
      const id = text(entry['id'], `${path}.id`);
      const files = object(entry[build], `${path}.${build}`);
      const file = (field: string): string =>
        join(directory, text(files[field], `${path}.${build}.${field}`));
      modules.set(id, { kind: 'instrumented', id, files: { code: file('code'), map: file('map') } });
    });
    for (const id of list(text)(manifest['unparsedModules'], 'unparsedModules')) {
      modules.set(id, { kind: 'unparsed', id });
    }
    const mutants = list(object)(manifest['mutants'], 'mutants');
    this.build = build;
    this.highestMutant = mutants.reduce(
      (highest, { id }, index) => Math.max(highest, positive(id, `mutants[${index}].id`)),
      0,
    );
    this.#modules = modules;
  }

  static read(directory: string, build: BuildKind): InstrumentedSource {
    const manifest = readFileSync(join(directory, 'manifest.json'), 'utf8');
    return new InstrumentedSource(manifest, directory, build);
  }

  moduleAt(path: string): ProjectModule | undefined {
    return this.#modules.get(path) ?? this.#modules.get(this.#realPath(path) ?? path);
  }

  moduleWithCodeOf(viteId: string): ProjectModule | undefined {
    if (queryOfOtherContent.test(viteId)) return undefined;
    return this.moduleAt(viteId.replace(/[?#].*$/s, ''));
  }

  read({ files }: InstrumentedModule): InstrumentedText {
    const map = parseSourceMap(readFileSync(files.map, 'utf8'), files.map);
    return { code: this.code(files), map, original: map.sourcesContent.join('') };
  }

  code({ code }: ModuleFiles): string {
    return readFileSync(code, 'utf8');
  }

  #realPath(path: string): string | undefined {
    if (!this.#realPaths.has(path)) {
      const exists = isAbsolute(path) && statSync(path, { throwIfNoEntry: false }) !== undefined;
      this.#realPaths.set(path, exists ? realpathSync.native(path) : undefined);
    }
    return this.#realPaths.get(path);
  }
}
