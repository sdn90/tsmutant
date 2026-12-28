import { globSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { createRequire, isBuiltin } from 'node:module';
import { dirname, join, resolve } from 'node:path';

import { moduleRunnerTransformSync, transformSync } from 'oxc-transform';

import type { Dependency } from '../build/manifest.ts';
import { vitestDirectory } from '../vitest/location.ts';

const isFile = (path: string): boolean => statSync(path, { throwIfNoEntry: false })?.isFile() ?? false;

function resolveFile(specifier: string, importer: string): string {
  const base = resolve(dirname(importer), specifier);
  const candidates = [
    base,
    `${base}.ts`,
    `${base}.tsx`,
    `${base}.js`,
    join(base, 'index.ts'),
    base.replace(/\.js$/, '.ts'),
  ];
  const found = candidates.find(isFile);
  if (found === undefined) throw new Error(`Cannot resolve ${specifier} from ${importer}`);
  return found;
}

function resolveDependency(specifier: string, importer: string): Dependency {
  if (isBuiltin(specifier)) return { kind: 'builtin', specifier, name: specifier };
  if (specifier.startsWith('.')) {
    return { kind: 'module', specifier, module: resolveFile(specifier, importer) };
  }
  const requireFromImporter = createRequire(importer);
  if (specifier === 'vitest' || specifier === 'vite-plus/test') {
    const directory = vitestDirectory(dirname(importer));
    return { kind: 'external', specifier, path: join(directory, 'dist/index.js') };
  }
  const path = requireFromImporter.resolve(specifier);
  return path.includes('/node_modules/')
    ? { kind: 'external', specifier, path }
    : { kind: 'module', specifier, module: path };
}

function manifestDependency(dependency: Dependency): Record<string, string> {
  const { specifier } = dependency;
  switch (dependency.kind) {
    case 'module':
      return { specifier, module: dependency.module };
    case 'external':
      return { specifier, external: dependency.path };
    case 'builtin':
      return { specifier, builtin: dependency.name };
    case 'unsupported':
      return { specifier, unsupported: dependency.reason };
  }
}

function transformModule(id: string): { readonly code: string; readonly specifiers: string[] } {
  const javascript = transformSync(id, readFileSync(id, 'utf8'), { sourcemap: true });
  const transformed = moduleRunnerTransformSync(id, javascript.code, { sourcemap: true });
  const [error] = [...javascript.errors, ...transformed.errors];
  if (error !== undefined) throw new Error(`${id}: ${error.message}`);
  const map = Buffer.from(JSON.stringify(transformed.map)).toString('base64');
  return {
    code: `${transformed.code}\n//# sourceURL=${id}\n//# sourceMappingURL=data:application/json;base64,${map}`,
    specifiers: [...new Set([...transformed.deps, ...transformed.dynamicDeps])],
  };
}

export const mutantWithoutEffect = 1;

export function buildProject(root: string, pattern: string, output: string): void {
  mkdirSync(join(output, 'modules'), { recursive: true });
  const specs = globSync(pattern, { cwd: root, exclude: ['node_modules/**'] })
    .map((path) => join(root, path))
    .sort();
  const numbers = new Map(specs.map((id, index) => [id, index]));
  const modules = [];
  for (const [id, number] of numbers) {
    const { code, specifiers } = transformModule(id);
    const dependencies = specifiers.map((specifier) => resolveDependency(specifier, id));
    for (const dependency of dependencies) {
      if (dependency.kind === 'module' && !numbers.has(dependency.module)) {
        numbers.set(dependency.module, numbers.size);
      }
    }
    const file = `modules/${number}.js`;
    writeFileSync(join(output, file), code);
    modules.push({
      id,
      baseline: file,
      mutant: file,
      dependencies: dependencies.map(manifestDependency),
      mutants: number === 0 ? { first: mutantWithoutEffect, count: 1 } : null,
    });
  }
  const testFiles = specs.map((module, id) => ({ id, module }));
  writeFileSync(
    join(output, 'manifest.json'),
    JSON.stringify({ root, modules, testFiles, mutants: [] }),
  );
}

if (import.meta.main) {
  const [root, pattern, output] = process.argv.slice(2);
  if (root === undefined || pattern === undefined || output === undefined) {
    throw new Error('Usage: node dev/build-project.ts <project> <test file pattern> <output>');
  }
  buildProject(resolve(root), pattern, resolve(output));
}
