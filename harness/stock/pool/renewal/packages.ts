import Module, { createRequire, registerHooks } from 'node:module';
import type { LoadFnOutput, ResolveFnOutput } from 'node:module';
import { dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { types } from 'node:util';

import { object } from '../../../parse.ts';

const require = createRequire(import.meta.url);

function callable(owner: object, name: string): (...input: unknown[]) => unknown {
  const value: unknown = Reflect.get(owner, name);
  if (typeof value !== 'function') throw new TypeError(`Node has no ${name}`);
  return value.bind(owner);
}

function esModuleCache(): Map<string, unknown> {
  const internals = object(require('internal/modules/esm/loader'), 'the ES module loader of Node');
  const loader = callable(internals, 'getOrInitializeCascadedLoader')();
  const cache: unknown = Reflect.get(Object(loader), 'loadCache');
  if (!types.isMap(cache)) throw new TypeError('Node has no cache of ES modules');
  return cache as Map<string, unknown>;
}

const esModules = esModuleCache();
const commonJsModules = require.cache;
const loadCommonJs = callable(Module, '_load');

const isVitest = (url: string): boolean => /\/(?:vitest|@vitest\/[^/]+)\/dist\//.test(url);
const isPackage = (url: string): boolean =>
  url.startsWith('file:') && url.includes('/node_modules/');
const scriptFormats: readonly unknown[] = ['module', 'commonjs', undefined];
const isPackageLoader = (url: string): boolean => url.endsWith('/vitest/dist/module-evaluator.js');

class ForgottenRequest extends Error {
  override name = 'ForgottenRequest';
}
const forgottenRequest = new ForgottenRequest();

const workerUrls = new Set<string>([import.meta.url]);
const workerPaths = new Set<string>();
const resolutions = new Map<string, ResolveFnOutput>();
const packageSources = new Map<string, LoadFnOutput>();
const requests = new Map<string, { readonly parentPath: string; readonly specifier: string }>();
let phase: 'worker starts' | 'runs load packages' | 'requests are forgotten' = 'worker starts';

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (phase === 'requests are forgotten') throw forgottenRequest;
    const { parentURL: parent = '', conditions, importAttributes } = context;
    const isRequire = conditions.includes('require');
    const key = JSON.stringify([isRequire, parent, specifier, importAttributes]);
    let resolution = resolutions.get(key);
    if (resolution === undefined) {
      resolution = { ...nextResolve(specifier, context), shortCircuit: true };
      resolutions.set(key, resolution);
    }
    const { url } = resolution;
    if (!url.startsWith('file:') || workerUrls.has(url)) return resolution;
    const isPartOfWorker =
      phase === 'worker starts' ||
      isVitest(url) ||
      (workerUrls.has(parent) && !isPackageLoader(parent));
    if (isPartOfWorker) {
      workerUrls.add(url);
      workerPaths.add(fileURLToPath(url));
    } else if (isRequire && parent.startsWith('file:')) {
      requests.set(key, { parentPath: fileURLToPath(parent), specifier });
    }
    return resolution;
  },
  load(url, context, nextLoad) {
    const key = `${context.conditions.includes('require')} ${url}`;
    const known = packageSources.get(key);
    if (known !== undefined) return known;
    const loaded = nextLoad(url, context);
    const { format, source } = loaded;
    if (!isPackage(url) || !scriptFormats.includes(format) || source == null) return loaded;
    const text = typeof source === 'string' ? source : new TextDecoder().decode(source);
    const script = { ...loaded, source: text, shortCircuit: true };
    packageSources.set(key, script);
    return script;
  },
});

export function endWorkerStart(): void {
  if (phase !== 'worker starts') return;
  for (const url of Map.prototype.keys.call(esModules)) workerUrls.add(url);
  phase = 'runs load packages';
}

export function packagesThatStay(): readonly string[] {
  return Object.keys(commonJsModules)
    .filter((path) => path.endsWith('.node') && !workerPaths.has(path))
    .map((path) => `the native addon ${path}`);
}

export function forgetPackages(): void {
  for (const url of Map.prototype.keys.call(esModules)) {
    if (!workerUrls.has(url) && !url.startsWith('node:')) {
      Map.prototype.delete.call(esModules, url);
    }
  }
  for (const path of Object.keys(commonJsModules)) {
    if (!workerPaths.has(path)) delete commonJsModules[path];
  }
  phase = 'requests are forgotten';
  for (const { parentPath, specifier } of requests.values()) {
    const parent = { id: parentPath, filename: parentPath, path: dirname(parentPath), paths: [] };
    try {
      loadCommonJs(specifier, parent);
    } catch (error) {
      if (error !== forgottenRequest) throw error;
    }
  }
  phase = 'runs load packages';
  requests.clear();
}
