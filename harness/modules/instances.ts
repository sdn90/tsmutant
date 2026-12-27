import { readFileSync } from 'node:fs';

import type { MutantSwitch } from '../run/switch.ts';
import { commonJsModule, exportAll } from './commonjs.ts';
import type { CompiledModule, ModuleGraph } from './graph.ts';

export type ModuleExports = Record<PropertyKey, unknown>;

interface ModuleInstance {
  readonly exports: ModuleExports;
  evaluation: Promise<void> | undefined;
  isEvaluated: boolean;
  waitsFor: ModuleInstance | undefined;
}

function isWaitingFor(instance: ModuleInstance, target: ModuleInstance): boolean {
  for (
    let current: ModuleInstance | undefined = instance;
    current !== undefined;
    current = current.waitsFor
  ) {
    if (current === target) return true;
  }
  return false;
}

function emptyExports(): ModuleExports {
  const exports: ModuleExports = Object.create(null);
  return Object.defineProperty(exports, Symbol.toStringTag, { value: 'Module' });
}

const unsupportedRequireProperties = ['cache', 'extensions'];

interface ModuleSurroundings {
  readonly specPath: string;
  readonly mutantSwitch: MutantSwitch;
  readonly environment: object;
  readonly harnessModule: (specifier: string) => object | undefined;
  readonly unsupported: (reason: string) => never;
}

export class ModuleInstances {
  readonly #graph: ModuleGraph;
  readonly #surroundings: ModuleSurroundings;
  readonly #requiredJson = new Map<string, unknown>();
  #instances = new Map<string, ModuleInstance>();

  constructor(graph: ModuleGraph, surroundings: ModuleSurroundings) {
    this.#graph = graph;
    this.#surroundings = surroundings;
  }

  discard(): void {
    this.#instances = new Map();
  }

  forgetEvaluated(id: string): void {
    if (this.#instances.get(id)?.isEvaluated) this.#instances.delete(id);
  }

  load(id: string): Promise<object> {
    return Promise.resolve(this.#loadModule(id, undefined));
  }

  #loadModule(id: string, importer: ModuleInstance | undefined): object | Promise<object> {
    const instance = this.#instances.get(id) ?? this.#instantiate(id);
    if (instance.isEvaluated) return instance.exports;
    if (importer !== undefined) {
      if (isWaitingFor(instance, importer)) return instance.exports;
      importer.waitsFor = instance;
    }
    instance.evaluation ??= this.#evaluate(this.#graph.module(id), instance);
    return instance.evaluation.then(() => {
      if (importer !== undefined) importer.waitsFor = undefined;
      return instance.exports;
    });
  }

  #instantiate(id: string): ModuleInstance {
    const instance: ModuleInstance = {
      exports: emptyExports(),
      evaluation: undefined,
      isEvaluated: false,
      waitsFor: undefined,
    };
    this.#instances.set(id, instance);
    return instance;
  }

  async #evaluate(module: CompiledModule, instance: ModuleInstance): Promise<void> {
    const commonJs = commonJsModule(instance.exports, module.id);
    await module.run(
      instance.exports,
      (specifier) => this.#import(module, specifier, instance),
      async (specifier) => this.#import(module, String(specifier), instance),
      (source) => exportAll(instance.exports, source),
      this.#importMeta(module),
      this.#surroundings.mutantSwitch,
      module.meta.dirname,
      module.meta.filename,
      commonJs,
      commonJs.exports,
      this.#requireFrom(module),
    );
    instance.isEvaluated = true;
  }

  #importMeta(module: CompiledModule): CompiledModule['meta'] & { readonly env: object } {
    const { environment, harnessModule, specPath } = this.#surroundings;
    const meta = { ...module.meta, env: environment };
    if (module.id === specPath) {
      Object.defineProperty(meta, 'vitest', {
        enumerable: true,
        configurable: true,
        get: () => harnessModule('vitest'),
      });
    }
    return meta;
  }

  #requireFrom(module: CompiledModule): (specifier: unknown) => unknown {
    const require = (specifier: unknown): unknown => this.#require(module, specifier);
    require.resolve = module.nativeRequire.resolve;
    for (const name of unsupportedRequireProperties) {
      Object.defineProperty(require, name, {
        get: () => this.#surroundings.unsupported(`require.${name}`),
      });
    }
    return require;
  }

  #require(module: CompiledModule, specifier: unknown): unknown {
    const { harnessModule, unsupported } = this.#surroundings;
    if (typeof specifier !== 'string') return unsupported('require of a non-string specifier');
    const replacement = harnessModule(specifier);
    if (replacement !== undefined) return replacement;
    const dependency = module.dependencies.get(specifier);
    if (dependency === undefined) {
      return unsupported(`require of the computed specifier "${specifier}"`);
    }
    switch (dependency.kind) {
      case 'module':
        return dependency.module.endsWith('.json')
          ? this.#requireJson(dependency.module)
          : unsupported(`require of project module "${specifier}"`);
      case 'external':
        return module.nativeRequire(specifier);
      case 'unsupported':
        return unsupported(`require of "${specifier}": ${dependency.reason}`);
    }
  }

  #requireJson(path: string): unknown {
    if (!this.#requiredJson.has(path)) {
      const text = readFileSync(path, 'utf8').replace(/^\u{feff}+/u, '');
      this.#requiredJson.set(path, JSON.parse(text));
    }
    return this.#requiredJson.get(path);
  }

  #import(
    module: CompiledModule,
    specifier: string,
    importer: ModuleInstance,
  ): object | Promise<object> {
    const harnessModule = this.#surroundings.harnessModule(specifier);
    if (harnessModule !== undefined) return harnessModule;
    const dependency = module.dependencies.get(specifier);
    if (dependency === undefined) {
      return this.#surroundings.unsupported(`import of the computed specifier "${specifier}"`);
    }
    switch (dependency.kind) {
      case 'module':
        return this.#loadModule(dependency.module, importer);
      case 'external':
        return dependency.load();
      case 'unsupported':
        return this.#surroundings.unsupported(`import of "${specifier}": ${dependency.reason}`);
    }
  }
}
