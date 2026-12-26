import { readFileSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import { baselineRecorder, mutantSwitch } from './switch_contract.mjs';

const AsyncFunction = (async () => {}).constructor;
const parameters = [
  '__vite_ssr_import__',
  '__vite_ssr_dynamic_import__',
  '__vite_ssr_exports__',
  '__vite_ssr_exportAll__',
  '__vite_ssr_import_meta__',
  '__tsmutant',
];

export const readManifest = (directory) =>
  JSON.parse(readFileSync(path.join(directory, 'manifest.json'), 'utf8'));

export const compileBody = (directory, file) =>
  new AsyncFunction(...parameters, readFileSync(path.join(directory, file), 'utf8'));

export function buildLoader(directory, build) {
  const modules = new Map(readManifest(directory).modules.map((module) => [module.id, module]));
  const switchObject = build === 'mutant' ? mutantSwitch() : baselineRecorder();
  const instances = new Map();

  const start = (id) => {
    if (!instances.has(id)) {
      const exports = Object.create(null, { [Symbol.toStringTag]: { value: 'Module' } });
      const instance = { exports, imports: new Set() };
      instances.set(id, instance);
      instance.finished = evaluate(id, instance);
      instance.finished.catch(() => {});
    }
    return instances.get(id);
  };

  const importsReach = (from, target, seen = new Set()) => {
    if (from === target) return true;
    if (seen.has(from)) return false;
    seen.add(from);
    return [...(instances.get(from)?.imports ?? [])].some((next) => importsReach(next, target, seen));
  };

  const evaluate = async (id, instance) => {
    const record = modules.get(id);
    const request = async (specifier) => {
      const target = record.dependencies.find((dependency) => dependency.specifier === specifier);
      if (target?.builtin) return import(target.builtin);
      if (target?.external) return import(pathToFileURL(target.external).href);
      if (!target?.module) throw new Error(`${id} cannot import ${specifier}: ${target?.unsupported}`);
      instance.imports.add(target.module);
      const imported = start(target.module);
      if (!importsReach(target.module, id)) await imported.finished;
      return imported.exports;
    };
    const exportAll = (source) => {
      for (const key of Object.keys(source)) {
        if (key === 'default' || key in instance.exports) continue;
        const get = () => source[key];
        Object.defineProperty(instance.exports, key, { enumerable: true, configurable: true, get });
      }
    };
    const meta = { url: pathToFileURL(id).href };
    await compileBody(directory, record[build])(
      request, request, instance.exports, exportAll, meta, switchObject,
    );
  };

  return async (id) => {
    const instance = start(id);
    await instance.finished;
    return instance.exports;
  };
}
