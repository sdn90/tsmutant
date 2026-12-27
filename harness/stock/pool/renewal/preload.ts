import { getEnvironmentData, setEnvironmentData } from 'node:worker_threads';

import { forkWorkerExecArgv } from '../../snapshot/fork.ts';

const workerHasStarted = 'tsmutant.workerHasStarted';

const position = process.execArgv.indexOf(import.meta.url);
if (position > 0) process.execArgv.splice(position - 2, 3);
for (const flag of forkWorkerExecArgv) {
  const index = process.execArgv.indexOf(flag);
  if (index >= 0) process.execArgv.splice(index, 1);
}

if (getEnvironmentData(workerHasStarted) === undefined) {
  setEnvironmentData(workerHasStarted, true);
  await import('./renewed-worker.ts');
}
