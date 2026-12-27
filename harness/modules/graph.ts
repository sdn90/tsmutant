import { readFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { pathToFileURL } from 'node:url';
import { runInThisContext } from 'node:vm';

import type { BuildKind, Dependency, Manifest, ModuleEntry } from '../build/manifest.ts';
import type { MutantSwitch } from '../run/switch.ts';
import type { ExternalModules } from './externals.ts';
import type { ModuleExports } from './instances.ts';

interface ImportMeta {
  readonly url: string;
  readonly filename: string;
  readonly dirname: string;
}

type ModuleBody = (
  exports: ModuleExports,
  importStatic: (specifier: string) => object | Promise<object>,
  importDynamic: (specifier: unknown) => Promise<object>,
  exportAll: (source: ModuleExports) => void,
  meta: ImportMeta & { readonly env: object },
  mutantSwitch: MutantSwitch,
) => Promise<void>;

type ModuleFactory = (dirname: string, filename: string) => ModuleBody;

const bodyParameters = [
  '__vite_ssr_exports__',
  '__vite_ssr_import__',
  '__vite_ssr_dynamic_import__',
  '__vite_ssr_exportAll__',
  '__vite_ssr_import_meta__',
  '__tsmutant',
].join(', ');

type CompiledDependency =
  | { readonly kind: 'module'; readonly module: string }
  | { readonly kind: 'external'; readonly load: () => Promise<object> }
  | { readonly kind: 'unsupported'; readonly reason: string };

export interface CompiledModule {
  readonly id: string;
  readonly run: ModuleBody;
  readonly meta: ImportMeta;
  readonly dependencies: ReadonlyMap<string, CompiledDependency>;
}

export class ModuleGraph {
  readonly #entries: Manifest['modules'];
  readonly #build: BuildKind;
  readonly #externals: ExternalModules;
  readonly #compiled = new Map<string, CompiledModule>();
  readonly #prepared = new Set<string>();

  constructor(entries: Manifest['modules'], build: BuildKind, externals: ExternalModules) {
    this.#entries = entries;
    this.#build = build;
    this.#externals = externals;
  }

  async prepare(root: string): Promise<boolean> {
    if (this.#prepared.has(root)) return false;
    const pending = [root];
    const seen = new Set(pending);
    const externals: Promise<unknown>[] = [];
    for (let id = pending.pop(); id !== undefined; id = pending.pop()) {
      for (const dependency of this.module(id).dependencies.values()) {
        if (dependency.kind === 'external') {
          externals.push(dependency.load());
        } else if (dependency.kind === 'module' && !seen.has(dependency.module)) {
          seen.add(dependency.module);
          pending.push(dependency.module);
        }
      }
    }
    await Promise.allSettled(externals);
    this.#prepared.add(root);
    return externals.length > 0;
  }

  module(id: string): CompiledModule {
    let module = this.#compiled.get(id);
    if (module === undefined) {
      const entry = this.#entries.get(id);
      if (entry === undefined) throw new Error(`The build has no module ${id}`);
      module = this.#compile(entry);
      this.#compiled.set(id, module);
    }
    return module;
  }

  #compile(entry: ModuleEntry): CompiledModule {
    const body = readFileSync(entry.buildFiles[this.#build], 'utf8');
    const filename = entry.id;
    const directory = dirname(entry.id);
    const factory = runInThisContext(
      `(function (__dirname, __filename) { return async function (${bodyParameters}) { "use strict"; ${body}\n}; })`,
      { filename },
    ) as ModuleFactory;
    return {
      id: entry.id,
      run: factory(directory, filename),
      meta: {
        url: pathToFileURL(filename).href,
        filename,
        dirname: directory,
      },
      dependencies: new Map(
        entry.dependencies.map((dependency) => [
          dependency.specifier,
          this.#compileDependency(dependency),
        ]),
      ),
    };
  }

  #compileDependency(dependency: Dependency): CompiledDependency {
    switch (dependency.kind) {
      case 'module':
        return dependency.module.endsWith('.cjs')
          ? { kind: 'unsupported', reason: 'a CommonJS module of the project' }
          : dependency;
      case 'unsupported':
        return dependency;
      case 'external':
        return { kind: 'external', load: () => this.#externals.loadFile(dependency.path) };
      case 'builtin':
        return { kind: 'external', load: () => this.#externals.loadBuiltin(dependency.name) };
    }
  }
}
