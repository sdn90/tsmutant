import { getEnvironmentData, setEnvironmentData } from 'node:worker_threads';

const workerHasStarted = 'tsmutant.workerHasStarted';

const position = process.execArgv.indexOf(import.meta.url);
if (position > 0) process.execArgv.splice(position - 2, 3);

if (getEnvironmentData(workerHasStarted) === undefined) {
  setEnvironmentData(workerHasStarted, true);
  await import('./renewed-worker.ts');
}
