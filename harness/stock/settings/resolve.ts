import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';

import type { Vitest } from 'vitest/node';

import { json, list, text } from '../../parse.ts';
import { machine } from '../../settings/machine.ts';
import { openVitest, projectsOfTestFiles } from '../instance.ts';
import { cacheDirectoryOutsideProject } from '../plugin/cache-directory.ts';
import { projectModulesOutsideOptimizer } from '../plugin/optimizer.ts';
import { pluginsInTestProjects } from '../plugin/test-projects.ts';
import { isInPackage, joinImports, ProjectImports } from './imports.ts';
import type { TestFileImports } from './imports.ts';

interface StockSettings {
  readonly testFiles: readonly string[];
  readonly imports: readonly TestFileImports[];
  readonly hasSetupFiles: boolean;
}

async function readSettings(
  vitest: Vitest,
  isListed: (testFile: string) => boolean,
): Promise<StockSettings> {
  const projects = await projectsOfTestFiles(vitest);
  const importsOf = new Map(vitest.projects.map((project) => [project, new ProjectImports(project)]));
  const testFiles = [...projects.keys()].filter((file) => !isInPackage(file) && isListed(file)).sort();
  const imports: TestFileImports[] = [];
  for (const file of testFiles) {
    const inProjects = projects.get(file)!.map((project) => importsOf.get(project)!.of(file));
    imports.push(joinImports(await Promise.all(inProjects)));
  }
  const hasSetupFiles = vitest.projects.some(
    ({ config }) => config.setupFiles.length > 0 || [config.globalSetup ?? []].flat().length > 0,
  );
  return { testFiles, imports, hasSetupFiles };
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
const root = resolve(project);
const inEachProject = [
  cacheDirectoryOutsideProject(cacheDirectory),
  projectModulesOutsideOptimizer((id) => id.startsWith(`${root}/`) && !isInPackage(id)),
];
const { vitest } = await openVitest(root, [...inEachProject, pluginsInTestProjects(inEachProject)]);
const settings = await readSettings(vitest, (testFile) => listed?.has(testFile) ?? true);
writeFileSync(output, JSON.stringify({ ...settings, machine: machine() }));
rmSync(cacheDirectory, { recursive: true, force: true });
process.exit();
