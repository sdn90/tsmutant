import { deepEqual } from 'node:assert/strict';
import { test } from 'node:test';

import { skipWithoutBinary, StockProject } from './stock-lane-project.ts';

const blockOneTime = `
  if (!existsSync('ran-once')) {
    writeFileSync('ran-once', '');
    await new Promise(() => {});
  }`;

const testFileWith = (parts: { readonly load: string; readonly body: string }): string => `
  import { existsSync, writeFileSync } from 'node:fs';
  import { expect, it } from 'vitest';
  import { one } from '../src/one';
  ${parts.load}
  it('is one', { timeout: 0 }, async () => {
    ${parts.body}
    expect(one()).toBe(1);
  });`;

const blocked = {
  load: testFileWith({ load: blockOneTime, body: '' }),
  tests: testFileWith({ load: '', body: blockOneTime }),
};

for (const [part, testFile] of Object.entries(blocked)) {
  test(
    `a baseline run that blocks in its ${part} runs again`,
    { skip: skipWithoutBinary, timeout: 120_000 },
    async (context) => {
      const project = new StockProject(context, {
        'src/one.ts': 'export const one = () => 1;',
        'vitest.config.ts': 'export default {};',
        'tests/one.test.ts': testFile,
      });
      const workingDirectory = process.cwd();
      process.chdir(project.root);
      context.after(() => process.chdir(workingDirectory));
      const limits = { loadMs: 5000, testsMs: 2000 };
      const { outcome } = await project.baselineWithLimits('tests/one.test.ts', limits);
      deepEqual(
        outcome.kind === 'completed' && outcome.tests.map(({ id, outcome }) => [id, outcome]),
        [['is one', 'passed']],
      );
    },
  );
}
