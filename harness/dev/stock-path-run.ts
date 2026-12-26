import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

import type { Plugin } from 'vite';
import type {} from 'vitest/config';

import type { BuildKind } from '../build/manifest.ts';
import { stockPathPlugins } from '../stock/plugin/plugin.ts';
import { vitestDirectory } from '../vitest/location.ts';
import { readStockResults } from './stock-results.ts';
import type { StockResults } from './stock-results.ts';

interface StockPathRequest {
  readonly root: string;
  readonly build: BuildKind | 'none';
  readonly instrumentedSource: string;
  readonly cacheDirectory: string;
  readonly output: string;
  readonly config?: string;
  readonly directory?: string;
  readonly testFiles?: readonly string[];
  readonly pool?: string;
  readonly mutant?: number;
}

interface StockPathOutcome {
  readonly results: StockResults;
  readonly failures: readonly string[];
  readonly projects: readonly string[];
  readonly error: { readonly name: string; readonly message: string } | null;
}

const activeMutantModule = join(import.meta.dirname, 'active-mutant.ts');

const activeMutant = (): Plugin => ({
  name: 'tsmutant:active-mutant',
  enforce: 'pre',
  config: {
    order: 'post',
    handler(config) {
      const test = (config.test ??= {});
      test.setupFiles = [activeMutantModule, ...[test.setupFiles ?? []].flat()];
    },
  },
  configResolved: ({ server }) => void server.fs.allow.push(import.meta.dirname),
});

export async function runStockPath(request: StockPathRequest): Promise<StockPathOutcome> {
  const { root, output, mutant = 0 } = request;
  const child = spawn(process.execPath, [import.meta.filename, JSON.stringify(request)], {
    cwd: root,
    stdio: ['ignore', 'ignore', 'pipe'],
    env: { ...process.env, CI: 'true', TSMUTANT_ACTIVE: String(mutant) },
  });
  let errors = '';
  child.stderr.on('data', (data: Buffer) => (errors += data));
  await once(child, 'close');
  if (!existsSync(`${output}.end`)) throw new Error(`vitest did not end:\n${errors}`);
  const end = JSON.parse(readFileSync(`${output}.end`, 'utf8')) as Pick<
    StockPathOutcome,
    'projects' | 'error'
  >;
  if (!existsSync(output)) return { results: new Map(), failures: [], ...end };
  const { testResults } = JSON.parse(readFileSync(output, 'utf8')) as {
    readonly testResults: readonly {
      readonly message: string;
      readonly assertionResults: readonly { readonly failureMessages: readonly string[] }[];
    }[];
  };
  const failures = testResults.flatMap(({ message, assertionResults }) => [
    message,
    ...assertionResults.flatMap(({ failureMessages }) => failureMessages),
  ]);
  return { results: readStockResults(root, output), failures: failures.filter(Boolean), ...end };
}

async function run(request: StockPathRequest): Promise<void> {
  const { root, build, config, directory, pool, output, testFiles = [] } = request;
  const entry = pathToFileURL(join(vitestDirectory(root), 'dist/node.js')).href;
  const { createVitest } = (await import(entry)) as typeof import('vitest/node');
  const plugins = build === 'none' ? [] : [activeMutant(), ...stockPathPlugins({ ...request, build })];
  let end: Pick<StockPathOutcome, 'projects' | 'error'> = { projects: [], error: null };
  try {
    const vitest = await createVitest(
      'test',
      {
        root,
        watch: false,
        reporters: ['json'],
        outputFile: output,
        ...(config !== undefined && { config }),
        ...(directory !== undefined && { dir: join(root, directory) }),
        ...(pool !== undefined && { pool }),
      },
      { plugins, ...(build === 'none' && { cacheDir: request.cacheDirectory }) },
    );
    end = { projects: vitest.projects.map(({ name }) => name), error: null };
    try {
      await vitest.start([...testFiles]);
    } finally {
      await vitest.close();
    }
  } catch (caught) {
    const { name, message } = caught instanceof Error ? caught : new Error(String(caught));
    const causes = caught instanceof AggregateError ? caught.errors.map(String) : [];
    end = { ...end, error: { name, message: [message, ...causes].join('\n') } };
  }
  writeFileSync(`${output}.end`, JSON.stringify(end));
}

if (import.meta.main) {
  await run(JSON.parse(process.argv[2]!) as StockPathRequest);
  process.exit();
}
