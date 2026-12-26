import type { Plugin } from 'vite';

import type { BuildKind } from '../../build/manifest.ts';
import { cacheDirectoryOutsideProject } from './cache-directory.ts';
import { completeness } from './completeness.ts';
import { InstrumentedSource } from './instrumented-source.ts';
import { instrumentation } from './instrumentation.ts';
import { projectModulesOutsideOptimizer } from './optimizer.ts';
import { pluginsInTestProjects } from './test-projects.ts';

export interface StockPathOptions {
  readonly instrumentedSource: string;
  readonly build: BuildKind;
  readonly cacheDirectory: string;
}

export function stockPathPlugins(options: StockPathOptions): Plugin[] {
  const source = InstrumentedSource.read(options.instrumentedSource, options.build);
  const check = completeness(source);
  const inEachProject = [
    instrumentation(source),
    cacheDirectoryOutsideProject(options.cacheDirectory),
    projectModulesOutsideOptimizer((id) => source.moduleWithCodeOf(id) !== undefined),
    check.inEachProject,
  ];
  return [...inEachProject, pluginsInTestProjects(inEachProject), check.inRootProject];
}
