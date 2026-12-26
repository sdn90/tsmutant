import { chdir, cwd } from 'node:process';
import { isMainThread } from 'node:worker_threads';

import { isSameProperty, propertiesOf, restoreProperties } from './properties.ts';
import type { Properties } from './properties.ts';

const isObject = (value: unknown): value is object =>
  (typeof value === 'object' && value !== null) || typeof value === 'function';

const hiddenPrototypes: readonly object[] = [
  Object.getPrototypeOf(Int8Array.prototype),
  Object.getPrototypeOf([][Symbol.iterator]()),
  Object.getPrototypeOf(async () => {}),
  Object.getPrototypeOf(function* () {}).prototype,
];

function sharedObjects(): ReadonlySet<object> {
  const globals = [...propertiesOf(globalThis).values()].map(({ value }) => value);
  const roots = [...globals, globalThis.crypto, globalThis.performance].filter(isObject);
  const objects = new Set<object>(hiddenPrototypes);
  for (const root of roots) {
    if (root === globalThis || root === process) continue;
    objects.add(root);
    const prototype = typeof root === 'function' ? root.prototype : Object.getPrototypeOf(root);
    if (isObject(prototype)) objects.add(prototype);
  }
  return objects;
}

type Listener = (...input: any[]) => void;

const eventState: ReadonlySet<PropertyKey> = new Set(['_events', '_eventsCount', '_exiting']);

function processProperties(): Properties {
  return new Map([...propertiesOf(process)].filter(([key]) => !eventState.has(key)));
}

const listenersOf = (): ReadonlyMap<string | symbol, ReadonlySet<Listener>> =>
  new Map(process.eventNames().map((name) => [name, new Set(process.rawListeners(name) as Listener[])]));

export interface ProcessState {
  readonly globals: Properties;
  readonly shared: ReadonlyMap<object, Properties>;
  readonly process: Properties;
  readonly listeners: ReadonlyMap<string | symbol, ReadonlySet<Listener>>;
  readonly environment: Readonly<NodeJS.ProcessEnv>;
  readonly directory: string;
}

const objectsOfProcess = sharedObjects();
let sharedProperties: ReadonlyMap<object, Properties> | undefined;

const libraryProperties = new WeakMap<object, Properties>();

function propertiesInLibrary(object: object): Properties {
  const known = libraryProperties.get(object);
  if (known !== undefined) return known;
  const properties = propertiesOf(object);
  libraryProperties.set(object, properties);
  return properties;
}

function pageClasses(globals: Properties): ReadonlyMap<object, Properties> {
  const classes = new Map<object, Properties>();
  for (const [key, { get }] of globals) {
    if (typeof key !== 'string' || get === undefined || !/^[A-Z]/.test(key)) continue;
    let object: unknown = Reflect.get(globalThis, key);
    if (typeof object !== 'function') continue;
    while (isObject(object) && object !== Function.prototype && !classes.has(object)) {
      classes.set(object, propertiesInLibrary(object));
      if ('prototype' in object && isObject(object.prototype)) {
        classes.set(object.prototype, propertiesInLibrary(object.prototype));
      }
      object = Object.getPrototypeOf(object);
    }
  }
  return classes;
}

function clearStorage(): void {
  const { sessionStorage } = globalThis;
  if (sessionStorage?.length > 0) sessionStorage.clear();
}

export function readProcessState(
  vitestObjects: readonly object[],
  page: 'has its own classes' | 'shares its classes',
): ProcessState {
  sharedProperties ??= new Map(
    [...objectsOfProcess, ...vitestObjects].map((object) => [object, propertiesOf(object)]),
  );
  const globals = propertiesOf(globalThis);
  return {
    globals,
    shared:
      page === 'shares its classes'
        ? new Map([...sharedProperties, ...pageClasses(globals)])
        : sharedProperties,
    process: processProperties(),
    listeners: listenersOf(),
    environment: { ...process.env },
    directory: cwd(),
  };
}

export function restoreProcessState(state: ProcessState): readonly string[] {
  clearStorage();
  const fixed = restoreProperties(globalThis, state.globals).map((key) => `the global ${key}`);
  for (const [object, properties] of state.shared) {
    const owner = typeof object === 'function' ? object.name : 'a shared object';
    fixed.push(...restoreProperties(object, properties).map((key) => `${key} of ${owner}`));
  }
  const ownKeys = new Set([...state.process.keys(), ...eventState]);
  for (const key of Reflect.ownKeys(process)) {
    if (!ownKeys.has(key)) Reflect.deleteProperty(process, key);
  }
  for (const [key, property] of state.process) {
    if (!isSameProperty(Reflect.getOwnPropertyDescriptor(process, key), property)) {
      Reflect.defineProperty(process, key, property);
    }
  }
  for (const name of process.eventNames()) {
    for (const listener of process.rawListeners(name)) {
      if (!state.listeners.get(name)?.has(listener)) {
        process.removeListener(name, listener as Listener);
      }
    }
  }
  for (const [name, listeners] of state.listeners) {
    const present = new Set(process.rawListeners(name));
    for (const listener of listeners) {
      if (!present.has(listener)) process.on(name, listener as Listener);
    }
  }
  for (const name of Object.keys(process.env)) {
    if (!(name in state.environment)) delete process.env[name];
  }
  for (const [name, value] of Object.entries(state.environment)) {
    if (process.env[name] !== value) process.env[name] = value;
  }
  if (isMainThread && cwd() !== state.directory) chdir(state.directory);
  return fixed;
}
