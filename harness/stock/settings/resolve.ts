import { createHash } from 'node:crypto';
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, relative, resolve } from 'node:path';

import type { TestProject, Vitest } from 'vitest/node';

import { json, list, text } from '../../parse.ts';
import { machine } from '../../settings/machine.ts';
import { MissingVitestError } from '../../vitest/location.ts';
import { installedVitest } from '../installed-vitest.ts';
import { openVitest, projectsOfTestFiles } from '../instance.ts';
import { cacheDirectoryOutsideProject } from '../plugin/cache-directory.ts';
import { projectModulesOutsideOptimizer } from '../plugin/optimizer.ts';
import { pluginsInTestProjects } from '../plugin/test-projects.ts';
import { isInPackage, joinImports, ProjectImports } from './imports.ts';
import type { TestFileImports } from './imports.ts';

interface StockSpec {
  readonly path: string;
  readonly project: string;
  readonly pool: string;
  readonly environment: string;
  readonly configDigest: string;
  readonly imports: TestFileImports;
  readonly setupFiles: readonly string[];
  readonly hasGlobalSetup: boolean;
}

interface StockSettings {
  readonly testFiles: readonly string[];
  readonly imports: readonly TestFileImports[];
  readonly specs: readonly StockSpec[];
  readonly setupFiles: readonly string[];
  readonly hasGlobalSetup: boolean;
  readonly coverageInclude: readonly string[] | null;
  readonly coverageExclude: readonly string[];
}

function stableJson(value: unknown, seen = new WeakSet<object>()): string {
  if (value === null || value === undefined) return String(value);
  if (typeof value === 'boolean' || typeof value === 'number') return JSON.stringify(value);
  if (typeof value === 'string') return JSON.stringify(value);
  if (typeof value === 'bigint' || typeof value === 'symbol' || typeof value === 'function') {
    return JSON.stringify(String(value));
  }
  if (value instanceof RegExp) return JSON.stringify(value.toString());
  if (typeof value !== 'object') return JSON.stringify(String(value));
  if (seen.has(value)) return '"[circular]"';
  seen.add(value);
  if (Array.isArray(value)) {
    return `[${value.map((item) => stableJson(item, seen)).join(',')}]`;
  }
  const entries = Object.entries(value)
    .filter(([, v]) => v !== undefined)
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([k, v]) => `${JSON.stringify(k)}:${stableJson(v, seen)}`);
  return `{${entries.join(',')}}`;
}

function relativeOrReal(root: string, filePath: string): string {
  const real = existsSync(filePath) ? realpathSync.native(filePath) : filePath;
  const rel = relative(root, real);
  return rel.startsWith('..') ? real : rel;
}

function normalizeAlias(root: string, alias: unknown): unknown {
  if (!Array.isArray(alias)) return alias;
  return alias.map((entry: unknown) => {
    if (typeof entry !== 'object' || entry === null) return entry;
    const find = Reflect.get(entry, 'find');
    const replacement = Reflect.get(entry, 'replacement');
    return {
      find: find instanceof RegExp ? find.toString() : String(find),
      replacement:
        typeof replacement === 'string' && replacement.startsWith('/')
          ? relativeOrReal(root, replacement)
          : replacement,
    };
  });
}

function configDigestOf(root: string, project: TestProject): string {
  const { config, vite } = project;
  const setupFiles = config.setupFiles.map((filePath) => relativeOrReal(root, filePath));
  const globalSetup = [config.globalSetup ?? []]
    .flat()
    .map((filePath) => relativeOrReal(root, filePath));
  const payload = {
    name: project.name,
    root: relativeOrReal(root, config.root),
    pool: config.pool,
    environment: config.environment,
    environmentOptions: config.environmentOptions ?? null,
    setupFiles,
    globalSetup,
    globals: config.globals,
    isolate: config.isolate,
    testTimeout: config.testTimeout,
    hookTimeout: config.hookTimeout,
    sequence: config.sequence,
    env: config.env ?? null,
    define: vite.config.define ?? null,
    alias: normalizeAlias(root, vite.config.resolve.alias),
  };
  return createHash('sha256').update(stableJson(payload)).digest('hex').slice(0, 16);
}

const compareStrings = (left: string, right: string): number =>
  left < right ? -1 : left > right ? 1 : 0;

async function readSettings(
  root: string,
  vitest: Vitest,
  isListed: (testFile: string) => boolean,
): Promise<StockSettings> {
  const projects = await projectsOfTestFiles(vitest);
  const importsOf = new Map(vitest.projects.map((project) => [project, new ProjectImports(project)]));
  const testFiles = [...projects.keys()].filter((file) => !isInPackage(file) && isListed(file)).sort();
  const imports: TestFileImports[] = [];
  const specs: StockSpec[] = [];
  for (const file of testFiles) {
    const fileProjects = projects.get(file)!;
    const perProject = await Promise.all(
      fileProjects.map(async (project) => {
        const projectImports = await importsOf.get(project)!.of(file);
        const setupFiles = [
          ...new Set(
            project.config.setupFiles.map((path) =>
              existsSync(path) ? realpathSync.native(path) : path,
            ),
          ),
        ];
        const hasGlobalSetup = [project.config.globalSetup ?? []].flat().length > 0;
        const spec: StockSpec = {
          path: file,
          project: project.name,
          pool: String(project.config.pool),
          environment: String(project.config.environment),
          configDigest: configDigestOf(root, project),
          imports: projectImports,
          setupFiles,
          hasGlobalSetup,
        };
        return { projectImports, spec };
      }),
    );
    imports.push(joinImports(perProject.map((item) => item.projectImports)));
    specs.push(...perProject.map((item) => item.spec));
  }
  specs.sort(
    (left, right) =>
      compareStrings(left.path, right.path) ||
      compareStrings(left.project, right.project) ||
      compareStrings(left.pool, right.pool) ||
      compareStrings(left.environment, right.environment) ||
      compareStrings(left.configDigest, right.configDigest),
  );
  const setupFiles = vitest.projects
    .flatMap(({ config }) => config.setupFiles)
    .map((path) => (existsSync(path) ? realpathSync.native(path) : path));
  const hasGlobalSetup = vitest.projects.some(
    ({ config }) => [config.globalSetup ?? []].flat().length > 0,
  );
  return {
    testFiles,
    imports,
    specs,
    setupFiles: [...new Set(setupFiles)],
    hasGlobalSetup,
    coverageInclude: vitest.config.coverage.include ?? null,
    coverageExclude: vitest.config.coverage.exclude ?? [],
  };
}

const [project, output, testFileList] = process.argv.slice(2);
if (project === undefined || output === undefined) {
  throw new Error('Usage: node stock/settings/resolve.ts <project directory> <output file> [test file list]');
}
const listed =
  testFileList === undefined
    ? undefined
    : new Set(list(text)(json(readFileSync(testFileList, 'utf8'), 'test files'), 'test files'));
const cacheDirectory = mkdtempSync(join(dirname(resolve(output)), 'settings-'));
const root = realpathSync.native(resolve(project));
try {
  const installed = installedVitest(root);
  const inEachProject = [
    cacheDirectoryOutsideProject(cacheDirectory, installed),
    projectModulesOutsideOptimizer((id) => id.startsWith(`${root}/`) && !isInPackage(id)),
  ];
  const { vitest } = await openVitest(root, [
    ...inEachProject,
    pluginsInTestProjects(inEachProject, installed),
  ]);
  const settings = await readSettings(root, vitest, (testFile) => listed?.has(testFile) ?? true);
  writeFileSync(output, JSON.stringify({ ...settings, machine: machine() }));
  rmSync(cacheDirectory, { recursive: true, force: true });
  process.exit();
} catch (error) {
  rmSync(cacheDirectory, { recursive: true, force: true });
  if (error instanceof MissingVitestError) {
    process.stderr.write(`${error.message}\n`);
    process.exit(1);
  }
  throw error;
}
