import { existsSync, readdirSync, realpathSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

import type { TestProject } from 'vitest/node';

import { cloudflarePool } from '../pool/worker-reuse.ts';

export type TestFileImports =
  | { readonly kind: 'modules'; readonly modules: readonly string[] }
  | { readonly kind: 'unknown' };

interface ModuleImports {
  readonly paths: readonly string[];
  readonly hasUnknown: boolean;
}

const nothing: ModuleImports = { paths: [], hasUnknown: false };
const computedImport = /__vite_ssr_dynamic_import__\((?!\s*(?:"[^"]*"|'[^']*'|`[^`$]*`)\s*[,)])/;
const moduleInCall =
  /\.(?:mock|doMock|importActual|importMock)\(\s*(?:"([^"]+)"|'([^']+)'|`([^`$]+)`)/g;

const withoutQuery = (id: string): string => id.replace(/[?#].*$/s, '');
export const isInPackage = (path: string): boolean => /[\\/]node_modules[\\/]/.test(path);

function mocksBeside(path: string): readonly string[] {
  const mock = join(dirname(path), '__mocks__', basename(path));
  return existsSync(mock) ? [mock] : [];
}

function mocksOfPackages(root: string): readonly string[] {
  const directory = join(root, '__mocks__');
  if (!existsSync(directory)) return [];
  return readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name));
}

export class ProjectImports {
  readonly #project: TestProject;
  readonly #modules = new Map<string, Promise<ModuleImports>>();

  constructor(project: TestProject) {
    this.#project = project;
  }

  async of(testFile: string): Promise<TestFileImports> {
    const { root, setupFiles, pool } = this.#project.config;
    if (pool === cloudflarePool) return { kind: 'unknown' };
    const seen = new Set([testFile, ...setupFiles, ...mocksOfPackages(root)]);
    let pending = [...seen];
    while (pending.length > 0) {
      const found = await Promise.all(pending.map((path) => this.#importsOf(path)));
      if (found.some(({ hasUnknown }) => hasUnknown)) return { kind: 'unknown' };
      pending = [...new Set(found.flatMap(({ paths }) => paths))].filter((path) => !seen.has(path));
      for (const path of pending) seen.add(path);
    }
    return { kind: 'modules', modules: [...seen].map((path) => realpathSync.native(path)).sort() };
  }

  #importsOf(path: string): Promise<ModuleImports> {
    let imports = this.#modules.get(path);
    if (imports === undefined) {
      imports = this.#read(path);
      this.#modules.set(path, imports);
    }
    return imports;
  }

  async #read(path: string): Promise<ModuleImports> {
    const { ssr } = this.#project.vite.environments;
    let transformed: Awaited<ReturnType<typeof ssr.transformRequest>>;
    try {
      transformed = await ssr.transformRequest(path);
    } catch {
      return { paths: [], hasUnknown: true };
    }
    if (transformed === null) return nothing;
    const { code, deps = [], dynamicDeps = [] } = transformed;
    const inCalls = await Promise.all(
      [...code.matchAll(moduleInCall)].map(async ([, double, single, template]) => {
        const resolved = await ssr.pluginContainer.resolveId((double ?? single ?? template)!, path);
        return resolved === null ? [] : [withoutQuery(resolved.id)];
      }),
    );
    const paths = [...deps, ...dynamicDeps]
      .map(withoutQuery)
      .map((id) => (id.startsWith('/@fs/') ? id.slice(4) : join(this.#project.config.root, id)))
      .concat(inCalls.flat())
      .filter((id) => !isInPackage(id) && existsSync(id));
    return {
      paths: [...paths, ...paths.flatMap(mocksBeside)],
      hasUnknown: computedImport.test(code),
    };
  }
}

export const joinImports = (imports: readonly TestFileImports[]): TestFileImports => {
  const modules = new Set<string>();
  for (const each of imports) {
    if (each.kind === 'unknown') return each;
    for (const path of each.modules) modules.add(path);
  }
  return { kind: 'modules', modules: [...modules].sort() };
};
