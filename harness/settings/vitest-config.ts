import { existsSync, realpathSync } from 'node:fs';
import { join, resolve, sep } from 'node:path';
import { pathToFileURL } from 'node:url';

import type { UserConfig } from 'vite';

import { environmentRefusal } from '../vitest/environment.ts';
import { vitestDirectory } from '../vitest/location.ts';
import { ProjectDefine, settingsOfDefines } from './defines.ts';
import type { ProjectSettings } from './project-settings.ts';
import { findTestFiles } from './test-files.ts';

type VitestNode = typeof import('vitest/node');
type VitestConfig = Awaited<ReturnType<VitestNode['resolveConfig']>>['vitestConfig'];

const supportedMajorVersions = new Set([4, 5]);
const configReader = 'tsmutant:config-reader';
const vitePlusPlugins = new Set([
  'vite-plus:vitest-resolver',
  'vite-plus:auto-inline-matcher-deps',
  'vite-plus:coverage-version-guard',
  'vite-plus:vitest-cache-paths',
]);

const isBuiltInPlugin = (name: string): boolean =>
  name === configReader || /^vitest(?::|$)/.test(name) || vitePlusPlugins.has(name);

interface ModuleAlias {
  readonly find: string;
  readonly replacement: string;
}

export interface ResolvedProject extends ProjectSettings {
  readonly testFiles: readonly string[];
  readonly projectRefusal: string | null;
  readonly fileRefusals: Readonly<Record<string, string>>;
  readonly aliases: readonly ModuleAlias[];
  readonly coverageInclude: readonly string[] | null;
  readonly coverageExclude: readonly string[];
}

const isEmpty = (value: unknown): boolean =>
  value === undefined || value === null || value === false || Object.keys(value).length === 0;

const projectScript = /\.(?:[jt]sx?|m[jt]s)$/;

function projectSetupFiles(root: string, listed: readonly string[]): readonly string[] | undefined {
  const inProject = `${realpathSync.native(root)}${sep}`;
  const setupFiles = listed
    .filter((path) => existsSync(path))
    .map((path) => realpathSync.native(path))
    .filter(
      (path) =>
        path.startsWith(inProject) &&
        !path.slice(inProject.length).split(sep).includes('node_modules') &&
        projectScript.test(path),
    );
  return setupFiles.length === listed.length ? setupFiles : undefined;
}

const vitest5InternalFiles = ['browser.js', 'runtime.js'];

const hasFastLoopLayout = (directory: string, version: string): boolean =>
  Number.parseInt(version, 10) !== 5 ||
  vitest5InternalFiles.every((file) => existsSync(join(directory, 'dist', file)));

function unsupportedSettings(
  config: VitestConfig,
  unsupportedDefines: readonly string[],
  directory: string,
  version: string,
  setupFiles: readonly string[] | undefined,
): string[] {
  const requirements: readonly (readonly [string, boolean])[] = [
    [`vitest ${version}`, supportedMajorVersions.has(Number.parseInt(version, 10))],
    ['vitest 5 internal layout', hasFastLoopLayout(directory, version)],
    ['setupFiles', setupFiles !== undefined],
    ['globalSetup', isEmpty(config.globalSetup)],
    ['runner', config.runner === undefined],
    ['retry', !config.retry],
    ...unsupportedDefines.map((setting) => [setting, false] as const),
    ['snapshotSerializers', isEmpty(config.snapshotSerializers)],
    ['snapshotEnvironment', isEmpty(config.snapshotEnvironment)],
    ['resolveSnapshotPath', Reflect.get(config, 'resolveSnapshotPath') === undefined],
    ['projects', isEmpty(config.projects)],
    ['includeSource', isEmpty(config.includeSource)],
    ['browser', !config.browser.enabled],
    ['tags', isEmpty(config.tags)],
    ['sequence.shuffle', !config.sequence.shuffle],
    ['sequence.hooks parallel', config.sequence.hooks !== 'parallel'],
    ['testNamePattern', config.testNamePattern === undefined],
  ];
  return requirements
    .filter(([, isSupported]) => !isSupported)
    .map(([setting]) => `project setting: ${setting}`);
}

const sameInFastLoop = 'tsconfigPaths';

async function pluginNames(plugins: unknown): Promise<readonly string[]> {
  const plugin = await plugins;
  if (Array.isArray(plugin)) return (await Promise.all(plugin.map(pluginNames))).flat();
  return isEmpty(plugin) ? [] : [String(Reflect.get(Object(plugin), 'name'))];
}

type AliasOptions = NonNullable<UserConfig['resolve']>['alias'];
type AliasEntry = Readonly<Record<'find' | 'replacement' | 'customResolver', unknown>>;

function aliasEntries(alias: AliasOptions): readonly AliasEntry[] {
  return Array.isArray(alias)
    ? alias.map(({ find, replacement, customResolver }) => ({ find, replacement, customResolver }))
    : Object.entries(alias ?? {}).map(([find, replacement]) => ({
        find,
        replacement,
        customResolver: undefined,
      }));
}

function moduleAlias({ find, replacement, customResolver }: AliasEntry): ModuleAlias | undefined {
  return typeof find === 'string' &&
    typeof replacement === 'string' &&
    customResolver === undefined
    ? { find, replacement }
    : undefined;
}

const needsVite = (alias: AliasOptions): boolean =>
  aliasEntries(alias).some((entry) => moduleAlias(entry) === undefined);

async function settingsOfVitePipeline(config: UserConfig): Promise<readonly string[]> {
  const plugins = await pluginNames(config.plugins);
  const resolveSettings = Object.entries(config.resolve ?? {})
    .filter(([name, value]) =>
      name === 'alias'
        ? needsVite(config.resolve?.alias)
        : name !== sameInFastLoop && !isEmpty(value),
    )
    .map(([name]) => `resolve.${name}`);
  const others = [
    ['esbuild', config.esbuild],
    ['oxc', Reflect.get(config, 'oxc')],
  ] as const;
  return [
    ...plugins
      .filter((name) => !isBuiltInPlugin(name))
      .map((name) => `plugin ${name}`),
    ...resolveSettings,
    ...(needsVite(config.test?.alias) ? ['test.alias'] : []),
    ...others.filter(([, value]) => !isEmpty(value)).map(([name]) => name),
  ].map((setting) => `project setting: ${setting}`);
}

function refusalsOfFiles(
  testFiles: readonly string[],
  environment: string,
): Readonly<Record<string, string>> {
  return Object.fromEntries(
    testFiles.flatMap((path) => {
      const refusal = environmentRefusal(path, environment);
      return refusal === undefined ? [] : [[path, refusal]];
    }),
  );
}

export async function resolveProjectSettings(root: string): Promise<ResolvedProject> {
  const directory = vitestDirectory(root);
  const vitestNode: VitestNode = await import(
    pathToFileURL(resolve(directory, 'dist/node.js')).href
  );
  let ownPipeline: readonly string[] = [];
  let ownDefine = new ProjectDefine();
  const resolved = await vitestNode.resolveConfig(
    { root, watch: false },
    {
      plugins: [
        {
          name: configReader,
          enforce: 'pre',
          config: {
            order: 'pre',
            async handler(projectConfig) {
              ownDefine = new ProjectDefine(projectConfig.define);
              ownPipeline = await settingsOfVitePipeline(projectConfig);
            },
          },
        },
      ],
    },
  );
  const config = resolved.vitestConfig ?? (Reflect.get(resolved, 'test') as VitestConfig);
  const viteConfig = resolved.viteConfig ?? resolved;
  const testFiles = await findTestFiles(directory, config);
  const setupFiles = projectSetupFiles(root, config.setupFiles);
  const scriptDefines =
    (Reflect.get(config, '_scriptDefines') as Readonly<Record<string, unknown>> | undefined) ?? {};
  const define = { ...(viteConfig.define ?? {}), ...scriptDefines };
  const defines = settingsOfDefines(ownDefine, config.defines ?? {}, define);
  const unsupported = unsupportedSettings(
    config,
    defines.unsupported,
    directory,
    vitestNode.version,
    setupFiles,
  );
  return {
    testFiles,
    projectRefusal: unsupported[0] ?? ownPipeline[0] ?? null,
    fileRefusals: refusalsOfFiles(testFiles, config.environment),
    aliases: aliasEntries(viteConfig.resolve?.alias).flatMap(
      (entry) => moduleAlias(entry) ?? [],
    ),
    coverageInclude: config.coverage.include ?? null,
    coverageExclude: config.coverage.exclude ?? [],
    environment: config.environment,
    globals: config.globals,
    unsupported,
    testTimeout: config.testTimeout,
    hookTimeout: config.hookTimeout,
    maxConcurrency: config.maxConcurrency,
    hookOrder: config.sequence.hooks === 'list' ? 'list' : 'stack',
    setupFiles: setupFiles ?? [],
    setupFileOrder: config.sequence.setupFiles === 'parallel' ? 'parallel' : 'list',
    passWithNoTests: config.passWithNoTests ?? false,
    env: Object.fromEntries(
      Object.entries(config.env ?? {}).map(([name, value]) => [name, String(value)]),
    ),
    ...defines.settings,
    runnerConfig: {
      root: config.root,
      name: config.name,
      allowOnly: config.allowOnly,
      strictTags: config.strictTags,
      clearMocks: config.clearMocks,
      mockReset: config.mockReset,
      restoreMocks: config.restoreMocks,
      unstubEnvs: config.unstubEnvs,
      unstubGlobals: config.unstubGlobals,
      fakeTimers: config.fakeTimers,
      expect: config.expect,
      sequence: { concurrent: config.sequence.concurrent },
      snapshotOptions: {
        expand: config.snapshotOptions.expand,
        snapshotFormat: config.snapshotOptions.snapshotFormat,
      },
    },
  };
}
