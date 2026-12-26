import { createRequire } from 'node:module';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

interface TestFileRules {
  readonly root: string;
  readonly dir?: string;
  readonly include: readonly string[];
  readonly exclude: readonly string[];
}

const dependencies = '**/node_modules/**';

export async function findTestFiles(
  vitestDirectory: string,
  { root, dir, include, exclude }: TestFileRules,
): Promise<readonly string[]> {
  const requireFromVitest = createRequire(join(vitestDirectory, 'package.json'));
  const { glob } = await import(pathToFileURL(requireFromVitest.resolve('tinyglobby')).href);
  const files: string[] = await glob(include, {
    dot: true,
    cwd: dir ?? root,
    ignore: [...exclude, dependencies],
    absolute: true,
    expandDirectories: false,
  });
  return files.sort();
}
