import { existsSync, statSync } from 'node:fs';
import { registerHooks } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';

import { buildLoader, readManifest } from './load_build.mjs';

const [directory, withoutMutants] = process.argv.slice(2);
const isFile = (path) => existsSync(path) && statSync(path).isFile();

const candidates = (base) => [base, `${base}.ts`, base.replace(/\.js$/, '.ts'), `${base}/index.ts`];

registerHooks({
  resolve(specifier, context, next) {
    const isLocal = specifier.startsWith('.') || specifier.startsWith('file:');
    const file = isLocal && candidates(fileURLToPath(new URL(specifier, context.parentURL))).find(isFile);
    if (!file) return next(specifier, context);
    return { url: pathToFileURL(file).href, format: 'module-typescript', shortCircuit: true };
  },
});

const loaders = {
  original: (id) => import(pathToFileURL(id).href),
  baseline: buildLoader(directory, 'baseline'),
  mutant: buildLoader(directory, 'mutant'),
  withoutMutants: buildLoader(withoutMutants, 'mutant'),
};
const alsoWithoutMutants = new Set(readManifest(withoutMutants).modules.map((module) => module.id));
const failures = [];
const totals = { modules: 0, exports: 0, comparedWithoutMutants: 0 };

for (const { id } of readManifest(directory).modules) {
  if (!id.includes('/src/') || id.endsWith('.spec.ts')) continue;
  const keys = {};
  for (const [name, load] of Object.entries(loaders)) {
    if (name === 'withoutMutants' && !alsoWithoutMutants.has(id)) continue;
    try {
      keys[name] = Object.keys(await load(id)).sort().join();
    } catch (error) {
      keys[name] = `failed: ${error?.stack}`;
      failures.push(`${id} ${name} ${keys[name]}`);
    }
  }
  totals.modules += 1;
  totals.exports += keys.original.split(',').filter(Boolean).length;
  totals.comparedWithoutMutants += 'withoutMutants' in keys ? 1 : 0;
  if (new Set(Object.values(keys)).size !== 1) failures.push(`${id}: ${JSON.stringify(keys)}`);
}
console.log(JSON.stringify({ ...totals, failures }));
