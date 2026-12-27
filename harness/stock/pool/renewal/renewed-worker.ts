import type { EventEmitter } from 'node:events';
import { isMainThread, parentPort } from 'node:worker_threads';

import { object } from '../../../parse.ts';
import type { JsonObject } from '../../../parse.ts';
import { parsePoolRequest, unrenewedState } from '../messages.ts';
import { limitHeapGrowth } from './memory.ts';
import { endWorkerStart, forgetPackages, packagesThatStay } from './packages.ts';
import { readProcessState, restoreProcessState } from './process-state.ts';
import type { ProcessState } from './process-state.ts';
import { isSameProperty, propertiesOf } from './properties.ts';
import type { Properties } from './properties.ts';
import { stopTimers } from './timers.ts';
import {
  endLateImports,
  forgetLateImports,
  forgetMockedModules,
  forgetTestDoubles,
  objectsThatTestsExtend,
  undoTestDoubles,
} from './vitest-state.ts';

type Listener = (message: unknown) => void;
type Emitter = Pick<EventEmitter, 'on' | 'removeAllListeners'>;

const { setImmediate } = globalThis;
const exit = process.exit.bind(process);
const host = (parentPort ?? process) as Emitter;
const on = host.on.bind(host);
const removeAllListeners = host.removeAllListeners.bind(host);
const send: (message: unknown) => void =
  parentPort === null ? process.send!.bind(process) : parentPort.postMessage.bind(parentPort);

let globalsWithoutPage: Properties = new Map();
let globalsWithPage: Properties = new Map();
let environment: unknown;
let beforeTests: ProcessState | undefined;
let receive: Listener | undefined;
let exitThatThrows: typeof process.exit | undefined;

function keepExitThatThrows(): void {
  exitThatThrows ??= process.exit;
  process.exit = exitThatThrows;
}

function readStateWhenFilesStart(context: JsonObject): void {
  const files = context['files'];
  if (!Array.isArray(files)) throw new TypeError('a run request has no files');
  Object.defineProperty(files, Symbol.iterator, {
    value: () => {
      endWorkerStart();
      forgetLateImports();
      keepExitThatThrows();
      beforeTests = readProcessState(
        objectsThatTestsExtend(),
        environment === 'happy-dom' ? 'shares its classes' : 'has its own classes',
      );
      return files.values();
    },
  });
}

function ignoreRejectionsOfEndedRun(): void {
  const listeners = process.rawListeners('unhandledRejection');
  const ignore = (): void => {};
  process.removeAllListeners('unhandledRejection');
  process.on('unhandledRejection', ignore);
  setImmediate(() => {
    process.removeListener('unhandledRejection', ignore);
    for (const listener of listeners) process.on('unhandledRejection', listener as () => void);
  });
}

function removeTraces(): void {
  if (beforeTests === undefined) {
    send(unrenewedState(['the state before the tests is unknown']));
    return;
  }
  undoTestDoubles();
  const traces = [...restoreProcessState(beforeTests), ...packagesThatStay()];
  if (traces.length > 0) send(unrenewedState(traces));
  forgetTestDoubles();
  forgetMockedModules();
  stopTimers();
  ignoreRejectionsOfEndedRun();
  endLateImports();
}

function removeTracesOfPage(): void {
  for (const key of new Set([...globalsWithoutPage.keys(), ...globalsWithPage.keys()])) {
    const property = globalsWithoutPage.get(key);
    if (isSameProperty(property, globalsWithPage.get(key))) continue;
    if (property === undefined) Reflect.deleteProperty(globalThis, key);
    else Reflect.defineProperty(globalThis, key, property);
  }
  globalsWithoutPage = new Map();
  globalsWithPage = new Map();
  beforeTests = undefined;
  forgetPackages();
  limitHeapGrowth();
}

function prepare(message: unknown): void {
  const request = parsePoolRequest(message);
  if (request.kind === 'start') {
    globalsWithoutPage = propertiesOf(globalThis);
    environment = object(request.context['environment'], 'the environment')['name'];
  }
  if (request.kind === 'run') {
    globalsWithPage = propertiesOf(globalThis);
    readStateWhenFilesStart(object(request.context, 'a run'));
  }
  if (request.kind === 'stop') removeTraces();
}

function reportFailure(renew: () => void): void {
  try {
    renew();
  } catch (error) {
    send(unrenewedState([String(error)]));
  }
}

host.on = (event: string | symbol, listener: Listener) => {
  if (event !== 'message' || receive !== undefined) return on(event, listener);
  receive = (message) => {
    reportFailure(() => prepare(message));
    listener(message);
  };
  return on(event, receive);
};

host.removeAllListeners = (event?: string | symbol) => {
  removeAllListeners(event);
  if (event === 'message' && receive !== undefined) {
    on('message', receive);
    reportFailure(removeTracesOfPage);
  }
  return host as EventEmitter;
};

if (isMainThread) {
  process.on('error', (error: NodeJS.ErrnoException) => {
    if (error.code === 'ERR_IPC_CHANNEL_CLOSED' || error.code === 'EPIPE') exit(1);
  });
}
