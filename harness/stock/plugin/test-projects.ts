import { existsSync, readFileSync, statSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';

import type { Plugin, ResolvedConfig } from 'vite';
import type { TestProjectConfiguration } from 'vitest/config';

import { json, object } from '../../parse.ts';
import type { InstalledVitest } from '../installed-vitest.ts';

type TestProjectName = NonNullable<NonNullable<ResolvedConfig['test']>['name']>;

export class UnsupportedTestProject extends Error {
  override name = 'UnsupportedTestProject';

  constructor(index: number, form: string) {
    super(
      `test.projects[${index}]: tsmutant cannot instrument ${form}. ` +
        'Use an inline project or the path of a config file.',
    );
  }
}

function defaultProjectName(directory: string): string {
  const path = join(directory, 'package.json');
  const name = existsSync(path)
    ? object(json(readFileSync(path, 'utf8'), path), path)['name']
    : undefined;
  return typeof name === 'string' && name !== '' ? name : basename(directory);
}

function settingsOfConfigFile(configFile: string): Plugin {
  let tags: unknown;
  return {
    name: 'tsmutant:config-file-project',
    enforce: 'pre',
    config(config) {
      const { name, tags: ownTags } = config.test ?? {};
      tags = ownTags;
      const label = typeof name === 'string' ? name : name?.label;
      return label ? undefined : { test: { name: defaultProjectName(dirname(configFile)) } };
    },
    configResolved: {
      order: 'post',
      handler: (config) => void Object.assign(config.test ?? {}, { tags }),
    },
  };
}

async function settingsThatExtendsDrops(
  path: string,
  index: number,
  { mode, inlineConfig }: ResolvedConfig,
  { loadVite }: InstalledVitest,
): Promise<{ readonly root?: string; readonly test?: { readonly name: TestProjectName } }> {
  const { loadConfigFromFile } = await loadVite();
  const { configLoader } = inlineConfig;
  const loaded = await loadConfigFromFile(
    { command: 'serve', mode },
    path,
    dirname(path),
    undefined,
    undefined,
    configLoader,
  );
  const { root, test = {} } = loaded?.config ?? {};
  if (test.projects !== undefined) {
    throw new UnsupportedTestProject(index, `"${path}", which has its own test.projects`);
  }
  const ownRoot = test.root ?? root;
  return {
    ...(ownRoot !== undefined && { root: resolve(dirname(path), ownRoot) }),
    ...(test.name !== undefined && { test: { name: test.name } }),
  };
}

function withPlugins(
  definition: TestProjectConfiguration,
  index: number,
  config: ResolvedConfig,
  plugins: readonly Plugin[],
  vitest: InstalledVitest,
): TestProjectConfiguration {
  const { root, configFile: rootConfigFile } = config;
  if (typeof definition === 'string') {
    const path = resolve(root, definition.replace('<rootDir>', root));
    if (path === rootConfigFile) return definition;
    if (!statSync(path, { throwIfNoEntry: false })?.isFile()) {
      throw new UnsupportedTestProject(index, `the directory or pattern "${definition}"`);
    }
    const project = {
      extends: path,
      root: dirname(path),
      plugins: [settingsOfConfigFile(path), ...plugins],
    };
    if (vitest.majorVersion < 5) return project;
    return async () => ({
      ...project,
      ...(await settingsThatExtendsDrops(path, index, config, vitest)),
    });
  }
  if (typeof definition === 'function') throw new UnsupportedTestProject(index, 'a function');
  if (definition instanceof Promise) throw new UnsupportedTestProject(index, 'a promise');
  return { ...definition, plugins: [...(definition.plugins ?? []), ...plugins] };
}

export const pluginsInTestProjects = (
  plugins: readonly Plugin[],
  vitest: InstalledVitest,
): Plugin => ({
  name: 'tsmutant:test-projects',
  enforce: 'pre',
  configResolved: {
    order: 'pre',
    handler(config) {
      const { test } = config;
      if (test?.projects === undefined) return;
      test.projects = test.projects.map((definition, index) =>
        withPlugins(definition, index, config, plugins, vitest),
      );
    },
  },
});
