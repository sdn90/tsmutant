import { pathToFileURL } from 'node:url';

type Namespace = Readonly<Record<PropertyKey, unknown>>;

const isObjectLike = (value: unknown): value is Namespace =>
  (typeof value === 'object' && value !== null) || typeof value === 'function';

function withDefaultExportNames(namespace: Namespace): object {
  let named = namespace;
  let defaultExport = namespace['default'];
  if (isObjectLike(defaultExport) && '__esModule' in defaultExport) {
    named = defaultExport;
    if ('default' in defaultExport) defaultExport = defaultExport['default'];
  }
  const fallback = isObjectLike(defaultExport) ? defaultExport : undefined;
  return new Proxy(named, {
    get: (target, name) =>
      name === 'default' ? defaultExport : (target[name] ?? fallback?.[name]),
    has: (target, name) =>
      name === 'default'
        ? defaultExport !== undefined
        : name in target || (fallback !== undefined && name in fallback),
    getOwnPropertyDescriptor(target, name) {
      const descriptor = Reflect.getOwnPropertyDescriptor(target, name);
      if (descriptor !== undefined || name !== 'default' || defaultExport === undefined) {
        return descriptor;
      }
      return { value: defaultExport, enumerable: true, configurable: true };
    },
  });
}

async function importExternal(target: string): Promise<object> {
  const namespace = (await import(target)) as Namespace;
  return target.endsWith('.mjs') || !('default' in namespace)
    ? namespace
    : withDefaultExportNames(namespace);
}

export class ExternalModules {
  readonly #loaded = new Map<string, Promise<object>>();

  loadFile(path: string): Promise<object> {
    return this.#load(pathToFileURL(path).href);
  }

  loadBuiltin(name: string): Promise<object> {
    return this.#load(name);
  }

  #load(target: string): Promise<object> {
    let external = this.#loaded.get(target);
    if (external === undefined) {
      external = importExternal(target);
      external.catch(() => {});
      this.#loaded.set(target, external);
    }
    return external;
  }
}
