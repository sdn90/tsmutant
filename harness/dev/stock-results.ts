import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { join, relative } from 'node:path';

import { vitestDirectory } from '../vitest/location.ts';

export type StockResults = ReadonlyMap<string, ReadonlyMap<string, string>>;

interface JsonReport {
  readonly testResults: readonly {
    readonly name: string;
    readonly assertionResults: readonly {
      readonly ancestorTitles: readonly string[];
      readonly title: string;
      readonly status: string;
    }[];
  }[];
}

const outcomes: Readonly<Record<string, string>> = {
  passed: 'passed',
  failed: 'failed',
  skipped: 'skipped',
  pending: 'skipped',
  todo: 'skipped',
};

export function runStockVitest(
  root: string,
  directory: string,
  report: string,
  {
    allowOnly = true,
    environment = {},
  }: { readonly allowOnly?: boolean; readonly environment?: NodeJS.ProcessEnv } = {},
): void {
  try {
    execFileSync(
      process.execPath,
      [
        join(vitestDirectory(root), 'vitest.mjs'),
        'run',
        `--dir=${directory}`,
        `--allowOnly=${allowOnly}`,
        '--reporter=json',
        `--outputFile=${report}`,
      ],
      { cwd: root, stdio: 'ignore', env: { ...process.env, CI: 'true', ...environment } },
    );
  } catch (error) {
    if (!existsSync(report)) throw error;
  }
}

export function readStockResults(root: string, report: string): StockResults {
  const { testResults } = JSON.parse(readFileSync(report, 'utf8')) as JsonReport;
  return new Map(
    testResults.map(({ name, assertionResults }) => {
      const tests = new Map<string, string>();
      for (const { ancestorTitles, title, status } of assertionResults) {
        const fullName = [...ancestorTitles, title].join(' > ');
        let id = fullName;
        for (let occurrence = 2; tests.has(id); occurrence += 1) id = `${fullName} #${occurrence}`;
        tests.set(id, outcomes[status] ?? status);
      }
      return [relative(root, name), tests];
    }),
  );
}
