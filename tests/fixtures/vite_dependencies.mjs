import { readFileSync } from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

import { readManifest } from './load_build.mjs';

const [directory, project] = process.argv.slice(2);
const vite = await import(pathToFileURL(path.join(project, 'node_modules/vite/dist/node/index.js')).href);
const failures = [];
let modules = 0;
let dependencies = 0;

for (const module of readManifest(directory).modules) {
  const text = readFileSync(module.id, 'utf8');
  const { code } = await vite.transformWithEsbuild(text, module.id, {
    target: 'esnext',
    tsconfigRaw: { compilerOptions: { verbatimModuleSyntax: true } },
  });
  const { deps, dynamicDeps } = await vite.moduleRunnerTransform(code, null, module.id, code);
  const specifiers = module.dependencies.map((dependency) => dependency.specifier);
  const isDynamicOnly = (specifier) => !deps.includes(specifier) && dynamicDeps.includes(specifier);
  const ours = specifiers.filter((specifier) => !isDynamicOnly(specifier));
  if (ours.join('\n') !== deps.join('\n')) {
    failures.push(`${module.id}: vite finds ${deps}, tsmutant finds ${ours}`);
  }
  const missing = dynamicDeps.filter((specifier) => !specifiers.includes(specifier));
  if (missing.length) failures.push(`${module.id}: no dynamic import of ${missing}`);
  modules += 1;
  dependencies += specifiers.length;
}
console.log(JSON.stringify({ modules, dependencies, failures }));
