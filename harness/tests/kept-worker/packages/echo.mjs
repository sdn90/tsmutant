import { parentPort } from 'node:worker_threads';

const host = parentPort ?? process;

host.on('message', (message) => {
  const answer = { message, execArgv: process.execArgv };
  host.removeAllListeners('message');
  if (parentPort === null) process.send(answer, () => process.disconnect());
  else parentPort.postMessage(answer);
  setTimeout(() => parentPort?.close(), 50);
});
