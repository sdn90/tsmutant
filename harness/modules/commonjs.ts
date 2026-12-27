import type { ModuleExports } from './instances.ts';

export interface CommonJsModule {
  exports: unknown;
}

function isPrimitive(value: unknown): value is null | undefined | string | number | boolean {
  return value === null || (typeof value !== 'object' && typeof value !== 'function');
}

function defineExport(exports: ModuleExports, name: PropertyKey, get: () => unknown): void {
  Object.defineProperty(exports, name, { enumerable: true, configurable: true, get });
}

export function exportAll(exports: ModuleExports, source: unknown): void {
  if (isPrimitive(source) || Array.isArray(source) || source instanceof Promise) return;
  const named = source as ModuleExports;
  for (const name in named) {
    if (name !== 'default' && !(name in exports)) defineExport(exports, name, () => named[name]);
  }
}

export function commonJsModule(moduleExports: ModuleExports, path: string): CommonJsModule {
  const interopsDefault = !path.endsWith('.mjs');
  let hasPrimitiveExports = false;

  const replaceDefault = (value: unknown): void => {
    if (value !== exports) exportAll(moduleExports, value);
    moduleExports['default'] = value;
  };

  const exports: ModuleExports = new Proxy(moduleExports, {
    get: (target, name, receiver) =>
      Reflect.get(Reflect.has(target, name) ? target : Object.prototype, name, receiver),
    getPrototypeOf: () => Object.prototype,
    set(_target, name, value) {
      if (name === 'default' && interopsDefault && value !== exports) {
        replaceDefault(value);
        return true;
      }
      if (!Reflect.has(moduleExports, 'default')) moduleExports['default'] = {};
      if (hasPrimitiveExports) {
        defineExport(moduleExports, name, () => undefined);
        return true;
      }
      const defaultExport = moduleExports['default'];
      if (!isPrimitive(defaultExport)) (defaultExport as ModuleExports)[name] = value;
      if (name !== 'default') defineExport(moduleExports, name, () => value);
      return true;
    },
  });

  return {
    get exports() {
      return exports;
    },
    set exports(value) {
      replaceDefault(value);
      hasPrimitiveExports = isPrimitive(value);
    },
  };
}
