import type { Plugin } from 'vite';

import type { BuildKind } from '../../build/manifest.ts';
import { installedVitest } from '../installed-vitest.ts';
import { cacheDirectoryOutsideProject } from './cache-directory.ts';
import { completeness } from './completeness.ts';
import { InstrumentedSource } from './instrumented-source.ts';
import { instrumentation } from './instrumentation.ts';
import { projectModulesOutsideOptimizer } from './optimizer.ts';
import { pluginsInTestProjects } from './test-projects.ts';

export interface StockPathOptions {
  readonly root?: string;
  readonly instrumentedSource: string;
  readonly build: BuildKind;
  readonly cacheDirectory: string;
}

export function stockPathPlugins(options: StockPathOptions): Plugin[] {
  const source = InstrumentedSource.read(options.instrumentedSource, options.build);
  const vitest = installedVitest(options.root ?? process.cwd());
  const check = completeness(source, vitest);
  const inEachProject = [
    instrumentation(source),
    cacheDirectoryOutsideProject(options.cacheDirectory, vitest),
    projectModulesOutsideOptimizer((id) => source.moduleWithCodeOf(id) !== undefined),
    check.inEachProject,
  ];
  return [...inEachProject, pluginsInTestProjects(inEachProject, vitest), check.inRootProject];
}
