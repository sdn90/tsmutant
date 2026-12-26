import { appendFileSync } from 'node:fs';

const progress = new URL('progress.jsonl', import.meta.url);
const record = event => appendFileSync(progress, `${JSON.stringify(event)}\n`);

export default class ProgressReporter {
  onTestModuleQueued({ moduleId }) {
    record({ started: moduleId });
  }

  onTestModuleEnd({ moduleId }) {
    record({ ended: moduleId });
  }

  onTestRunEnd(_testModules, unhandledErrors) {
    for (const { VITEST_TEST_PATH: testFile = null, message } of unhandledErrors) {
      record({ unhandled: { testFile, message: String(message) } });
    }
  }
}
