import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

import { resolveProjectSettings } from '../settings/vitest-config.ts';
import { readManifest } from '../build/manifest.ts';
import { buildProject, mutantWithoutEffect } from './build-project.ts';
import { runStockVitest } from './stock-results.ts';

const cache = join(import.meta.dirname, '../../target/harness-corpus');

export interface Corpus {
  readonly root: string;
  readonly build: string;
  readonly settings: string;
  readonly stockReport: string;
}

export interface CorpusBuild {
  readonly directory: string;
  readonly mutantWithoutEffectOn: (spec: string) => number;
}

export const developmentBuild = ({ build }: Corpus): CorpusBuild => ({
  directory: build,
  mutantWithoutEffectOn: () => mutantWithoutEffect,
});

export function tsmutantBuild({ root, build, settings }: Corpus, binary: string): CorpusBuild {
  const directory = `${build}-tsmutant`;
  execFileSync(binary, ['build', root, `--out=${directory}`, `--settings=${settings}`]);
  const { modules } = readManifest(directory);
  const { mutants } = JSON.parse(readFileSync(join(directory, 'manifest.json'), 'utf8')) as {
    readonly mutants: readonly { readonly id: number; readonly module: string }[];
  };
  const firstMutants = new Map(mutants.toReversed().map(({ id, module }) => [module, id]));

  const importedBy = (spec: string): ReadonlySet<string> => {
    const seen = new Set([spec]);
    for (const id of seen) {
      for (const dependency of modules.get(id)?.dependencies ?? []) {
        if (dependency.kind === 'module') seen.add(dependency.module);
      }
    }
    return seen;
  };
  return {
    directory,
    mutantWithoutEffectOn(spec) {
      const imported = importedBy(spec);
      const unrelated = [...firstMutants].find(([module]) => !imported.has(module));
      if (unrelated === undefined) throw new Error(`${spec} imports each mutated module`);
      return unrelated[1];
    },
  };
}

export async function prepareCorpus(source: string): Promise<Corpus> {
  const revision = execFileSync('git', ['-C', source, 'rev-parse', 'HEAD'], { encoding: 'utf8' });
  const directory = join(cache, revision.trim());
  const root = join(directory, 'project');
  const build = join(directory, 'build');
  const settings = join(directory, 'settings.json');
  const stockReport = join(directory, 'stock.json');

  mkdirSync(directory, { recursive: true });
  if (!existsSync(root)) {
    const copyOptions = process.platform === 'darwin' ? '-Rc' : '-R';
    execFileSync('cp', [copyOptions, source, `${root}.partial`]);
    renameSync(`${root}.partial`, root);
  }
  if (!existsSync(stockReport)) runStockVitest(root, 'src', stockReport);
  buildProject(root, 'src/**/*.spec.ts', build);
  writeFileSync(settings, JSON.stringify(await resolveProjectSettings(root)));
  return { root, build, settings, stockReport };
}
