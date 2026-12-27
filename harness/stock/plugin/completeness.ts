import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';

import type { EnvironmentModuleNode, Plugin, ResolvedConfig } from 'vite';
import type {} from 'vitest/config';
import type { TestProject, Vitest } from 'vitest/node';

import { json, list, object, text } from '../../parse.ts';
import type { InstalledVitest } from '../installed-vitest.ts';
import { AuxiliaryWorkers } from './auxiliary-workers.ts';
import type { InstrumentedSource } from './instrumented-source.ts';
import { switchModule } from './instrumentation.ts';

export class UninstrumentedModules extends Error {
  override name = 'UninstrumentedModules';
  readonly modules: readonly string[];

  constructor(modules: readonly string[]) {
    super(`vitest loaded project modules without their mutants:\n${modules.join('\n')}`);
    this.modules = modules;
  }
}

export class NoInstrumentedProject extends Error {
  override name = 'NoInstrumentedProject';

  constructor() {
    super('vitest started no test project with the tsmutant plugin. A plugin of the project changed `test.projects`.');
  }
}

export class UnsupportedVitestSetting extends Error {
  override name = 'UnsupportedVitestSetting';

  constructor(project: string, setting: string) {
    super(`The project "${project}" uses ${setting}, where tsmutant cannot follow its modules.`);
  }
}

const importsSwitch = ({ importedModules }: EnvironmentModuleNode): boolean =>
  [...importedModules].some(({ file }) => file === switchModule);

function sourcesOfBundle(entry: string): readonly string[] {
  const files = new Set([entry]);
  const sources = new Set<string>();
  for (const file of files) {
    if (!existsSync(`${file}.map`)) continue;
    const map = object(json(readFileSync(`${file}.map`, 'utf8'), `${file}.map`), file);
    for (const source of list(text)(map['sources'], `${file}.map.sources`)) {
      sources.add(resolve(dirname(file), source));
    }
    for (const [, chunk] of readFileSync(file, 'utf8').matchAll(/["'](\.\/[^"']+\.js)["']/g)) {
      files.add(resolve(dirname(file), chunk!));
    }
  }
  return [...sources];
}

function modulesLoadedByNode(project: TestProject): readonly string[] {
  const { externalizeCache } = object(Reflect.get(project, '_resolver'), 'the vitest resolver');
  if (!(externalizeCache instanceof Map)) {
    throw new TypeError('vitest has no map of the modules that Node loads');
  }
  return [...externalizeCache.values()].filter((path) => typeof path === 'string');
}

export function uninstrumentedModules(
  project: TestProject,
  source: InstrumentedSource,
  loadedBesideVite: readonly string[] = [],
): readonly string[] {
  const { vite } = project;
  const found = new Set<string>();
  for (const file of loadedBesideVite.flatMap((path) => [path, ...sourcesOfBundle(path)])) {
    const module = source.moduleAt(file);
    if (module !== undefined) found.add(module.id);
  }
  for (const { moduleGraph } of Object.values(vite.environments)) {
    for (const [id, node] of moduleGraph.idToModuleMap) {
      if (node.transformResult === null || importsSwitch(node)) continue;
      const module = source.moduleWithCodeOf(id);
      if (module !== undefined) found.add(module.id);
    }
  }
  for (const external of modulesLoadedByNode(project)) {
    const path = external.replace(/^file:\/\//, '').replace(/\?.*$/, '');
    const own = path.startsWith(vite.config.cacheDir) ? sourcesOfBundle(path) : [path];
    for (const file of own) {
      const module = source.moduleAt(file);
      if (module !== undefined) found.add(module.id);
    }
  }
  return [...found].sort();
}

function failOnBrowserMode({ test }: ResolvedConfig): void {
  if (test?.projects !== undefined || !test?.browser?.enabled) return;
  const name = typeof test.name === 'string' ? test.name : (test.name?.label ?? '');
  throw new UnsupportedVitestSetting(name, 'the browser mode');
}

function failWithoutModuleRunner({ name, config }: TestProject): void {
  if (config.experimental.viteModuleRunner === false) {
    throw new UnsupportedVitestSetting(name, 'experimental.viteModuleRunner: false');
  }
}

export function completeness(
  source: InstrumentedSource,
  { majorVersion }: InstalledVitest,
): {
  readonly inEachProject: Plugin;
  readonly inRootProject: Plugin;
} {
  const checked = new Set<Vitest>();
  const failWithoutInstrumentedProject = (): void => {
    if (checked.size === 0) throw new NoInstrumentedProject();
  };
  const auxiliaryWorkers = new AuxiliaryWorkers();
  const inEachProject: Plugin = {
    name: 'tsmutant:completeness',
    configResolved: failOnBrowserMode,
    configureVitest({ vitest, project }) {
      failWithoutModuleRunner(project);
      if (checked.has(vitest)) return;
      checked.add(vitest);
      vitest.config.reporters.push({
        onTestRunStart() {
          for (const each of vitest.projects) auxiliaryWorkers.observe(each);
        },
        onTestRunEnd() {
          const projects = new Set([vitest.getRootProject(), ...vitest.projects]);
          const modules = [...projects].flatMap((each) =>
            uninstrumentedModules(each, source, auxiliaryWorkers.modulesOf(each)),
          );
          if (modules.length > 0) throw new UninstrumentedModules([...new Set(modules)]);
        },
      });
    },
  };
  const inRootProject: Plugin = {
    name: 'tsmutant:completeness-of-projects',
    configureServer: {
      order: 'post',
      handler({ config: { test = {} } }) {
        const projectsHaveStarted = majorVersion < 5;
        if (projectsHaveStarted) return failWithoutInstrumentedProject();
        test.reporters = [
          ...[test.reporters ?? []].flat(),
          { onTestRunStart: failWithoutInstrumentedProject },
        ] as NonNullable<typeof test.reporters>;
      },
    },
  };
  return { inEachProject, inRootProject };
}
