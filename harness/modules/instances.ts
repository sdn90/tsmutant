import type { MutantSwitch } from '../run/switch.ts';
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

function exportAll(exports: ModuleExports, source: ModuleExports): void {
  for (const name in source) {
    if (name === 'default' || name in exports) continue;
    Object.defineProperty(exports, name, {
      enumerable: true,
      configurable: true,
      get: () => source[name],
    });
  }
}

function emptyExports(): ModuleExports {
  const exports: ModuleExports = Object.create(null);
  return Object.defineProperty(exports, Symbol.toStringTag, { value: 'Module' });
}

interface ModuleSurroundings {
  readonly mutantSwitch: MutantSwitch;
  readonly environment: object;
  readonly harnessModule: (specifier: string) => object | undefined;
  readonly unsupported: (reason: string) => never;
}

export class ModuleInstances {
  readonly #graph: ModuleGraph;
  readonly #surroundings: ModuleSurroundings;
  #instances = new Map<string, ModuleInstance>();

  constructor(graph: ModuleGraph, surroundings: ModuleSurroundings) {
    this.#graph = graph;
    this.#surroundings = surroundings;
  }

  discard(): void {
    this.#instances = new Map();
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
    await module.run(
      instance.exports,
      (specifier) => this.#import(module, specifier, instance),
      async (specifier) => this.#import(module, String(specifier), instance),
      (source) => exportAll(instance.exports, source),
      { ...module.meta, env: this.#surroundings.environment },
      this.#surroundings.mutantSwitch,
      module.meta.dirname,
      module.meta.filename,
    );
    instance.isEvaluated = true;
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
