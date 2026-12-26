import { fork } from 'node:child_process';
import { once } from 'node:events';
import type { EventEmitter } from 'node:events';
import { join } from 'node:path';
import { Worker } from 'node:worker_threads';

import { expect, it } from 'vitest';

const echo = join(import.meta.dirname, 'packages/echo.mjs');

async function answersUntilExit(host: EventEmitter): Promise<unknown[]> {
  const answers: unknown[] = [];
  host.on('message', (answer) => answers.push(answer));
  await once(host, 'exit');
  return answers;
}

it('starts a child process', { timeout: 20_000 }, async ({ task }) => {
  const child = fork(echo);
  child.send('hello');
  child.send('again');
  const answers = await answersUntilExit(child);
  Object.assign(task.meta, { answers });
  expect(answers).toMatchObject([{ message: 'hello' }]);
});

it('starts a thread', { timeout: 20_000 }, async ({ task }) => {
  const thread = new Worker(echo);
  thread.postMessage('hello');
  thread.postMessage('again');
  const answers = await answersUntilExit(thread);
  Object.assign(task.meta, { answers });
  expect(answers).toMatchObject([{ message: 'hello' }]);
});
