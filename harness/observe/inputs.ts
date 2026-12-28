import fs from 'node:fs';
import { registerHooks, syncBuiltinESMExports } from 'node:module';
import os from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { getCallSites } from 'node:util';

import type { ObservedInputs } from '../protocol.ts';

export interface ObserverConfig {
  readonly projectRoot: string;
  readonly ignoredDirs: readonly string[];
}

interface Observations {
  readonly envKeys: Set<string>;
  readonly fsReads: Set<string>;
  envAll: boolean;
  loadedNativeAddon: boolean;
  externalEffect: string | null;
}

export type SharedPackages = 'none' | 'all' | ReadonlySet<string>;

interface Observer {
  projectRoot: string;
  ignoredDirs: readonly string[];
  run: Observations | undefined;
  sharedPackages: SharedPackages;
  paused: number;
  hasBuiltinHooks: boolean;
  readonly ofPackages: Map<string, Observations>;
  readonly ofUnknownPackages: Observations;
  readonly runTempDirs: Set<string>;
  readonly hookedModules: Set<string>;
  readonly wrappers: WeakMap<object, object>;
  readonly rawEnvironments: WeakMap<object, NodeJS.ProcessEnv>;
  readonly exists: typeof fs.existsSync;
  readonly realpath: (path: string) => string;
  readonly readdir: typeof fs.readdirSync;
  readonly tmpdir: () => string;
}

type Values = readonly unknown[];
type Note = (values: Values) => void;
type Adopt = (result: unknown) => void;

const observerKey = Symbol.for('tsmutant.inputObserver');
const harnessDirectory = dirname(import.meta.dirname);
const installedDirectory = /(?:^|\/)node_modules(?:\/|$)/;
const hostPackage =
  /\/node_modules\/(?:vitest|vite|vite-plus|vite-node|rolldown|rollup|esbuild|std-env|tinypool|@vitest\/[^/]+|@rolldown\/[^/]+|@voidzero-dev\/[^/]+)\//;

const nothing = (): Observations => ({
  envKeys: new Set(),
  fsReads: new Set(),
  envAll: false,
  loadedNativeAddon: false,
  externalEffect: null,
});

function observer(): Observer {
  const holder = fs as unknown as Record<symbol, Observer | undefined>;
  const known = holder[observerKey];
  if (known !== undefined) return known;
  const created: Observer = {
    projectRoot: '/',
    ignoredDirs: [],
    run: undefined,
    sharedPackages: 'none',
    paused: 0,
    hasBuiltinHooks: false,
    ofPackages: new Map(),
    ofUnknownPackages: nothing(),
    runTempDirs: new Set(),
    hookedModules: new Set(),
    wrappers: new WeakMap(),
    rawEnvironments: new WeakMap(),
    exists: fs.existsSync,
    realpath: fs.realpathSync.native,
    readdir: fs.readdirSync,
    tmpdir: os.tmpdir,
  };
  Object.defineProperty(fs, observerKey, { value: created });
  return created;
}

function add(into: Observations, from: Observations | ObservedInputs): void {
  for (const key of from.envKeys) into.envKeys.add(key);
  for (const path of from.fsReads) into.fsReads.add(path);
  into.envAll ||= from.envAll;
  into.loadedNativeAddon ||= from.loadedNativeAddon;
  into.externalEffect ??= from.externalEffect;
}

const reported = (observations: Observations): ObservedInputs => ({
  envKeys: [...observations.envKeys].sort(),
  envAll: observations.envAll,
  fsReads: [...observations.fsReads].sort(),
  loadedNativeAddon: observations.loadedNativeAddon,
  externalEffect: observations.externalEffect,
});

export function joinObservedInputs(...inputs: readonly ObservedInputs[]): ObservedInputs {
  const joined = nothing();
  for (const input of inputs) add(joined, input);
  return reported(joined);
}

export function startObservingInputs(sharedPackages: SharedPackages = 'none'): void {
  const state = observer();
  state.run = nothing();
  state.sharedPackages = sharedPackages;
}

export function takeObservedInputs(): ObservedInputs {
  const { run = nothing(), sharedPackages, ofPackages, ofUnknownPackages } = observer();
  const taken = nothing();
  add(taken, run);
  if (sharedPackages === 'all') {
    add(taken, ofUnknownPackages);
    for (const observations of ofPackages.values()) add(taken, observations);
  } else if (sharedPackages !== 'none') {
    add(taken, ofUnknownPackages);
    for (const name of sharedPackages) {
      const observations = ofPackages.get(name);
      if (observations !== undefined) add(taken, observations);
    }
  }
  return reported(taken);
}

export function addObservedInputs(inputs: ObservedInputs): void {
  const { run } = observer();
  if (run !== undefined) add(run, inputs);
}

export function pauseObservedInputs<T>(work: () => T): T {
  const state = observer();
  state.paused += 1;
  try {
    return work();
  } finally {
    state.paused -= 1;
  }
}

function currentRun(): Observations | undefined {
  const { run, paused } = observer();
  return paused === 0 ? run : undefined;
}

interface CallStack {
  readonly hasProject: boolean;
  readonly hasPackage: boolean;
  readonly hasHost: boolean;
  readonly packages: readonly string[];
  readonly firstOfTests: 'package' | 'project' | undefined;
}

const isBelow = (directory: string, path: string): boolean =>
  path === directory || path.startsWith(directory.endsWith('/') ? directory : `${directory}/`);

function packageNameFromPath(path: string): string | undefined {
  const marker = '/node_modules/';
  const at = path.lastIndexOf(marker);
  if (at === -1) return undefined;
  const rest = path.slice(at + marker.length);
  const parts = rest.split('/');
  if (rest.startsWith('@')) {
    return parts.length >= 2 ? `${parts[0]}/${parts[1]}` : undefined;
  }
  return parts[0] || undefined;
}

function packageObservations(name: string): Observations {
  const { ofPackages } = observer();
  let known = ofPackages.get(name);
  if (known === undefined) {
    known = nothing();
    ofPackages.set(name, known);
  }
  return known;
}

function callers(): CallStack {
  let hasProject = false;
  let hasPackage = false;
  let hasHost = false;
  let firstOfTests: 'package' | 'project' | undefined;
  const packages = new Set<string>();
  for (const { scriptName } of getCallSites(200)) {
    const path = scriptName.startsWith('file:') ? fileURLToPath(scriptName) : scriptName;
    if (path.startsWith('node:')) continue;
    if (hostPackage.test(path)) {
      hasHost = true;
      continue;
    }
    if (isBelow(harnessDirectory, path)) {
      if (installedDirectory.test(relative(harnessDirectory, path))) {
        hasPackage = true;
        firstOfTests ??= 'package';
        const name = packageNameFromPath(path);
        if (name !== undefined) packages.add(name);
      } else {
        hasHost = true;
      }
      continue;
    }
    if (installedDirectory.test(path)) {
      hasPackage = true;
      firstOfTests ??= 'package';
      const name = packageNameFromPath(path);
      if (name !== undefined) packages.add(name);
    } else {
      hasProject = true;
      firstOfTests ??= 'project';
    }
  }
  return { hasProject, hasPackage, hasHost, packages: [...packages], firstOfTests };
}

function noteEnv(keys: readonly string[]): void {
  const run = currentRun();
  if (run === undefined || run.envAll || keys.every((key) => run.envKeys.has(key))) return;
  const stack = callers();
  if (!stack.hasProject && !stack.hasPackage) return;
  for (const { envKeys } of [run, ...stack.packages.map(packageObservations)]) {
    for (const key of keys) envKeys.add(key);
  }
}

function noteWholeEnv(): void {
  const run = currentRun();
  if (run === undefined || run.envAll) return;
  const stack = callers();
  if (!stack.hasProject && !stack.hasPackage) return;
  run.envAll = true;
  for (const name of stack.packages) packageObservations(name).envAll = true;
}

function noteEffect(effect: string): void {
  const run = currentRun();
  if (run === undefined) return;
  run.externalEffect ??= effect;
  const stack = callers();
  if (stack.hasPackage && !stack.hasProject) {
    for (const name of stack.packages) packageObservations(name).externalEffect ??= effect;
  }
}

function noteMachineValue(name: string): void {
  if (callers().firstOfTests === 'project') noteEffect(name);
}

function noteNativeAddon(): void {
  const run = currentRun();
  if (run === undefined) return;
  run.loadedNativeAddon = true;
  for (const name of callers().packages) packageObservations(name).loadedNativeAddon = true;
}

function canonical(path: string): string {
  const { realpath } = observer();
  for (let existing = path; ; existing = dirname(existing)) {
    try {
      return join(realpath(existing), relative(existing, path));
    } catch {
      if (existing === dirname(existing)) return path;
    }
  }
}

function pathOf(value: unknown): string | undefined {
  if (typeof value === 'string') return resolve(value);
  if (value instanceof Uint8Array) return resolve(new TextDecoder().decode(value));
  const { protocol, href } = Object(value) as Partial<URL>;
  return protocol === 'file:' ? fileURLToPath(String(href)) : undefined;
}

const isPrivate = (path: string): boolean => {
  const { ignoredDirs, runTempDirs } = observer();
  return [harnessDirectory, ...ignoredDirs, ...runTempDirs].some((directory) =>
    isBelow(directory, path),
  );
};

function noteRead(
  value: unknown,
  sharing: 'by caller' | 'always' = 'by caller',
  kind: 'read' | 'probe' = 'read',
): void {
  const run = currentRun();
  const path = pathOf(value);
  if (run === undefined || path === undefined) return;
  const place = canonical(path);
  if (installedDirectory.test(place) || isPrivate(place)) return;
  const { projectRoot, ofUnknownPackages, exists } = observer();
  const isOutside = !isBelow(projectRoot, place);
  if (isOutside && !(kind === 'probe' && !exists(place))) {
    noteEffect('fs read outside project');
    return;
  }
  const read = isOutside ? place : relative(projectRoot, isBelow(projectRoot, path) ? path : place);
  run.fsReads.add(read);
  const stack = callers();
  for (const name of stack.packages) packageObservations(name).fsReads.add(read);
  const isOfUnknownCaller = !stack.hasProject && !stack.hasPackage && !stack.hasHost;
  if (sharing === 'always' || isOfUnknownCaller) {
    ofUnknownPackages.fsReads.add(read);
  }
}

function noteListing([directory, options]: Values): void {
  noteRead(directory);
  const path = pathOf(directory);
  if (path === undefined || Object(options).recursive !== true || currentRun() === undefined) return;
  try {
    for (const entry of observer().readdir(path, { recursive: true, withFileTypes: true })) {
      if (entry.isDirectory()) noteRead(join(entry.parentPath, entry.name));
    }
  } catch {
    return;
  }
}

function noteRealpath([value]: Values): void {
  const path = pathOf(value);
  if (path !== resolve(observer().tmpdir())) noteRead(value);
}

function noteWrite(value: unknown): void {
  const path = pathOf(value);
  if (path !== undefined && !isPrivate(canonical(path))) noteEffect('fs write');
}

const writeFlags =
  fs.constants.O_WRONLY |
  fs.constants.O_RDWR |
  fs.constants.O_CREAT |
  fs.constants.O_TRUNC |
  fs.constants.O_APPEND;

function noteOpen([path, flags]: Values): void {
  const isWrite =
    typeof flags === 'number'
      ? (flags & writeFlags) !== 0
      : typeof flags === 'string' && /[wa+x]/.test(flags);
  if (isWrite) noteWrite(path);
  else noteRead(path);
}

function noteDatabase([path, options]: Values): void {
  if (path === ':memory:' || path === '') return;
  const { readOnly, allowExtension } = Object(options);
  if (allowExtension === true) noteNativeAddon();
  if (readOnly === true) noteRead(path);
  else noteWrite(path);
}

function noteReadThenWrite([from, to]: Values): void {
  noteRead(from);
  noteWrite(to);
}

const canHoldRunTempDir = (prefix: string): boolean => {
  const parent = canonical(dirname(prefix));
  return parent === canonical(observer().tmpdir()) || isPrivate(parent);
};

const adoptTempDir: Adopt = (result) => {
  const path = pathOf(typeof result === 'object' ? Object(result).path : result);
  if (path !== undefined) observer().runTempDirs.add(canonical(path));
};

function wrapped(owner: object, name: string, wrap: (original: Function) => object): void {
  const property = Reflect.getOwnPropertyDescriptor(owner, name);
  const original: unknown = property?.value;
  if (property === undefined || typeof original !== 'function') return;
  const { wrappers } = observer();
  if (wrappers.get(original) === original) return;
  let wrapper = wrappers.get(original);
  if (wrapper === undefined) {
    wrapper = wrap(original);
    wrappers.set(original, wrapper);
    wrappers.set(wrapper, wrapper);
  }
  Object.defineProperty(owner, name, { ...property, value: wrapper });
}

function noteCalls(owner: object, names: readonly string[], note: (name: string) => Note): void {
  for (const name of names) {
    const noteCall: Note = (values) => {
      if (currentRun() !== undefined) note(name)(values);
    };
    wrapped(
      owner,
      name,
      (original) =>
        new Proxy(original, {
          apply(target, self, values) {
            noteCall(values);
            return Reflect.apply(target, self, values);
          },
          construct(target, values, newTarget) {
            noteCall(values);
            return Reflect.construct(target, values, newTarget);
          },
        }),
    );
  }
}

const withSync = (names: readonly string[]): readonly string[] =>
  names.flatMap((name) => [name, `${name}Sync`]);

const probeCalls = withSync(['access', 'exists', 'lstat', 'stat']);
const contentReadCalls = [
  ...withSync(['openAsBlob', 'readFile', 'readlink', 'statfs']),
  'createReadStream',
  'watch',
  'watchFile',
];
const writeCalls = [
  ...withSync(['appendFile', 'chmod', 'chown', 'lchmod', 'lchown', 'lutimes', 'mkdir', 'rm']),
  ...withSync(['rmdir', 'truncate', 'unlink', 'utimes', 'writeFile']),
  'createWriteStream',
];

function wrapTempDirCall(original: Function): object {
  return new Proxy(original, {
    apply(target, self, values) {
      const prefix = pathOf(`${String(values[0])}x`);
      if (currentRun() === undefined || prefix === undefined) {
        return Reflect.apply(target, self, values);
      }
      if (!canHoldRunTempDir(prefix)) {
        noteEffect('fs write');
        return Reflect.apply(target, self, values);
      }
      const done: unknown = values.at(-1);
      if (typeof done === 'function') {
        const adoptThenEnd = (error: unknown, path: unknown): unknown => {
          if (path !== undefined) adoptTempDir(path);
          return Reflect.apply(done, undefined, [error, path]);
        };
        return Reflect.apply(target, self, [...values.slice(0, -1), adoptThenEnd]);
      }
      const result: unknown = Reflect.apply(target, self, values);
      if (!(result instanceof Promise)) {
        adoptTempDir(result);
        return result;
      }
      return result.then((path: unknown) => {
        adoptTempDir(path);
        return path;
      });
    },
  });
}

function hookFiles(owner: object): void {
  for (const name of withSync(['realpath'])) {
    noteCalls(Object(Reflect.get(owner, name)), ['native'], () => noteRealpath);
    noteCalls(owner, [name], () => noteRealpath);
  }
  noteCalls(owner, probeCalls, () => ([path]) => noteRead(path, 'by caller', 'probe'));
  noteCalls(owner, contentReadCalls, () => ([path]) => noteRead(path, 'by caller', 'read'));
  noteCalls(owner, withSync(['readdir', 'opendir']), () => noteListing);
  noteCalls(owner, withSync(['open']), () => noteOpen);
  noteCalls(owner, writeCalls, () => ([path]) => noteWrite(path));
  noteCalls(owner, withSync(['copyFile', 'cp', 'link']), () => noteReadThenWrite);
  noteCalls(owner, withSync(['rename']), () => (paths) => paths.slice(0, 2).forEach(noteWrite));
  noteCalls(owner, withSync(['symlink']), () => ([, path]) => noteWrite(path));
  for (const name of withSync(['mkdtemp', 'mkdtempDisposable'])) {
    wrapped(owner, name, wrapTempDirCall);
  }
}

const effectOf =
  (module: string) =>
  (name: string): Note =>
  () =>
    noteEffect(`${module}.${name}`);

const machineValueOf =
  (module: string) =>
  (name: string): Note =>
  () =>
    noteMachineValue(`${module}.${name}`);

const machineValues = [
  ...['availableParallelism', 'cpus', 'freemem', 'getPriority', 'hostname', 'loadavg'],
  ...['networkInterfaces', 'release', 'totalmem', 'uptime', 'userInfo', 'version'],
];

function hookBuiltins(): void {
  const builtin = process.getBuiltinModule;
  hookFiles(fs);
  hookFiles(fs.promises);
  noteCalls(os, machineValues, machineValueOf('os'));
  noteCalls(os, ['homedir'], () => () => noteEnv(['HOME', 'USERPROFILE']));
  noteCalls(os, ['tmpdir'], () => () => noteEnv(['TMPDIR', 'TMP', 'TEMP']));
  const net = builtin('node:net');
  const processes = builtin('node:child_process');
  noteCalls(builtin('node:http'), ['request', 'get'], effectOf('http'));
  noteCalls(builtin('node:https'), ['request', 'get'], effectOf('https'));
  noteCalls(net.Socket.prototype, ['connect'], effectOf('net'));
  noteCalls(net.Server.prototype, ['listen'], effectOf('net'));
  noteCalls(builtin('node:dgram'), ['createSocket'], effectOf('dgram'));
  for (const dns of [builtin('node:dns'), builtin('node:dns/promises')]) {
    const lookups = Object.keys(dns).filter((name) => /^(?:lookup|resolve|reverse)/i.test(name));
    noteCalls(dns, lookups, effectOf('dns'));
  }
  noteCalls(processes, ['spawnSync', 'execSync', 'execFileSync'], effectOf('child_process'));
  noteCalls(processes.ChildProcess.prototype, ['spawn'], effectOf('child_process'));
  noteCalls(builtin('node:worker_threads'), ['Worker'], effectOf('worker_threads'));
  noteCalls(builtin('node:module'), ['findPackageJSON'], () => noteNativeAddon);
  registerHooks({
    resolve(specifier, context, nextResolve) {
      hookLateBuiltin(specifier);
      try {
        const resolution = nextResolve(specifier, context);
        noteResolution(specifier, context, resolution.url);
        return resolution;
      } catch (error) {
        noteResolution(specifier, context, undefined);
        throw error;
      }
    },
  });
}

function hookLateBuiltin(specifier: string): void {
  const state = observer();
  const isPackageLoader = specifier === 'node:module' || specifier === 'module';
  if (isPackageLoader && state.sharedPackages !== 'none') state.sharedPackages = 'all';
  if (!['node:sqlite', 'node:wasi', 'wasi'].includes(specifier)) return;
  if (state.hookedModules.has(specifier)) return;
  state.hookedModules.add(specifier);
  const late = process.getBuiltinModule(specifier);
  if (late === undefined) return;
  noteCalls(late, ['DatabaseSync'], () => noteDatabase);
  noteCalls(late, ['WASI'], () => noteNativeAddon);
  syncBuiltinESMExports();
}

function noteResolution(
  specifier: string,
  { parentURL, conditions }: { readonly parentURL?: string | undefined; readonly conditions: readonly string[] },
  url: string | undefined,
): void {
  if (currentRun() === undefined) return;
  if (url?.startsWith('file:')) noteRead(new URL(url), 'always');
  const isPath = /^(?:\.{0,2}\/|\.{1,2}$|file:)/.test(specifier);
  if (!isPath || (!specifier.startsWith('file:') && !parentURL?.startsWith('file:'))) return;
  const requested = fileURLToPath(new URL(specifier, parentURL));
  noteRead(requested, 'always');
  if (conditions.includes('require')) noteRead(dirname(requested), 'always');
}

export function getRawEnv(): NodeJS.ProcessEnv {
  const { env } = process;
  return observer().rawEnvironments.get(env) ?? env;
}

function hookEnvironment(): void {
  const { wrappers, rawEnvironments } = observer();
  const raw = getRawEnv();
  let proxy = wrappers.get(raw) as NodeJS.ProcessEnv | undefined;
  if (proxy === undefined) {
    const note = (key: string | symbol): void => {
      if (typeof key === 'string') noteEnv([key]);
    };
    proxy = new Proxy(raw, {
      get(target, key) {
        note(key);
        return Reflect.get(target, key);
      },
      set: (target, key, value) => Reflect.set(target, key, value),
      has(target, key) {
        note(key);
        return Reflect.has(target, key);
      },
      getOwnPropertyDescriptor(target, key) {
        note(key);
        return Reflect.getOwnPropertyDescriptor(target, key);
      },
      ownKeys(target) {
        noteWholeEnv();
        return Reflect.ownKeys(target);
      },
    });
    wrappers.set(raw, proxy);
    rawEnvironments.set(proxy, raw);
  }
  Object.defineProperty(process, 'env', {
    configurable: true,
    enumerable: true,
    writable: true,
    value: proxy,
  });
}

function hookProcess(): void {
  noteCalls(process, ['loadEnvFile'], () => ([path = '.env']) => noteRead(path));
  noteCalls(process, ['dlopen'], () => noteNativeAddon);
  const machineCalls = ['availableMemory', 'constrainedMemory', 'binding', '_linkedBinding'];
  noteCalls(process, machineCalls, machineValueOf('process'));
  noteCalls(process.report, ['getReport'], machineValueOf('process.report'));
  noteCalls(process, ['getBuiltinModule'], () => ([name]) => hookLateBuiltin(String(name)));
}

function hookGlobals(): void {
  noteCalls(globalThis, ['fetch', 'WebSocket', 'EventSource'], (name) => () => noteEffect(name));
  const prototype: object = Object.getPrototypeOf(globalThis.navigator ?? {});
  const property = Reflect.getOwnPropertyDescriptor(prototype, 'hardwareConcurrency');
  if (property?.get === undefined) return;
  const holder = { get: property.get };
  noteCalls(holder, ['get'], () => () => noteMachineValue('navigator.hardwareConcurrency'));
  if (holder.get !== property.get) {
    Object.defineProperty(prototype, 'hardwareConcurrency', { ...property, get: holder.get });
  }
}

function observeEnvironment(): void {
  if (!observer().rawEnvironments.has(process.env)) hookEnvironment();
  syncBuiltinESMExports();
}

function noteReadOfConfigCode([value]: Values): void {
  const path = pathOf(value);
  if (path === undefined) return;
  const { run, projectRoot } = observer();
  const place = canonical(path);
  if (!isBelow(projectRoot, place) || installedDirectory.test(place)) return;
  const stack = callers();
  if (stack.hasProject || stack.hasPackage) run?.fsReads.add(relative(projectRoot, place));
}

export function observeConfigCode(projectRoot: string): void {
  observer().projectRoot = canonical(resolve(projectRoot));
  const reads = [...withSync(['open', 'readFile']), 'createReadStream'];
  for (const owner of [fs, fs.promises]) noteCalls(owner, reads, () => noteReadOfConfigCode);
  observeEnvironment();
  startObservingInputs();
}

export function observeWholeEnvironment(): void {
  const { run } = observer();
  if (run !== undefined) run.envAll = true;
}

export function noteEnumerationOfEnvironment<Environment extends object>(
  environment: Environment,
): Environment {
  const { wrappers } = observer();
  const known = wrappers.get(environment) as Environment | undefined;
  if (known !== undefined) return known;
  const noted = new Proxy(environment, {
    ownKeys(target) {
      noteWholeEnv();
      return Reflect.ownKeys(target);
    },
  });
  wrappers.set(environment, noted);
  wrappers.set(noted, noted);
  return noted;
}

export function installInputObserver({ projectRoot, ignoredDirs }: ObserverConfig): void {
  const state = observer();
  state.projectRoot = canonical(resolve(projectRoot));
  state.ignoredDirs = ignoredDirs.map((directory) => canonical(resolve(directory)));
  if (!state.hasBuiltinHooks) {
    state.hasBuiltinHooks = true;
    hookBuiltins();
  }
  hookProcess();
  hookGlobals();
  observeEnvironment();
  syncBuiltinESMExports();
}
