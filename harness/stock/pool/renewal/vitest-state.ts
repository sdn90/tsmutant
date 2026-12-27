import { object } from '../../../parse.ts';
import type { JsonObject } from '../../../parse.ts';

type Call = (...input: unknown[]) => unknown;

function method(owner: JsonObject, name: string): Call {
  const value = owner[name];
  if (typeof value !== 'function') throw new TypeError(`vitest has no ${name}`);
  return value.bind(owner);
}

const member = (owner: object, name: string): JsonObject & object =>
  Object(Reflect.get(owner, name));

const publicApi = (): JsonObject =>
  object(Reflect.get(globalThis, '__vitest_index__'), 'the vitest API');

function findFirstReader<Owner extends object>(
  prototype: Owner,
  name: string,
  read: () => void,
): Owner | undefined {
  const property = Reflect.getOwnPropertyDescriptor(prototype, name);
  const original: unknown = property?.value;
  if (typeof original !== 'function') throw new TypeError(`${name} is not a method`);
  let reader: Owner | undefined;
  Object.defineProperty(prototype, name, {
    ...property,
    value(this: Owner, ...input: unknown[]) {
      reader ??= this;
      return Reflect.apply(original, this, input);
    },
  });
  try {
    read();
  } finally {
    Object.defineProperty(prototype, name, property!);
  }
  return reader;
}

function firstReader<Owner extends object>(prototype: Owner, name: string, read: () => void): Owner {
  const reader = findFirstReader(prototype, name, read);
  if (reader === undefined) throw new TypeError(`vitest does not use ${name}`);
  return reader;
}

const unusedPlugin = (): void => {};

const pluginsOf = (chai: JsonObject): object =>
  firstReader(Array.prototype, 'indexOf', () => method(chai, 'use')(unusedPlugin));

const mocksThatVitestHolds = (vi: JsonObject): Set<unknown> | undefined =>
  findFirstReader(Set.prototype, 'forEach', () => method(vi, 'clearAllMocks')());

export function objectsThatTestsExtend(): readonly object[] {
  const { chai, expect } = publicApi();
  const matchers = object(
    Reflect.get(globalThis, Symbol.for('$$jest-matchers-object')),
    'the vitest matchers',
  );
  return [
    Object(expect),
    member(member(Object(chai), 'Assertion'), 'prototype'),
    Object(matchers['matchers']),
    Object(matchers['customEqualityTesters']),
    Object(Reflect.get(globalThis, Symbol.for('asymmetric-matchers-object'))),
    globalThis.console,
    pluginsOf(object(chai, 'the chai API')),
  ];
}

export function undoTestDoubles(): void {
  const vi = member(publicApi(), 'vi');
  for (const undo of ['useRealTimers', 'unstubAllGlobals', 'unstubAllEnvs', 'restoreAllMocks']) {
    method(vi, undo)();
  }
}

export function forgetTestDoubles(): void {
  const vi = member(publicApi(), 'vi');
  const held = mocksThatVitestHolds(vi);
  if (held === undefined) method(vi, 'resetAllMocks')();
  else held.clear();
}

const workerState = (): JsonObject =>
  object(Reflect.get(globalThis, '__vitest_worker__'), 'the vitest worker');

export function forgetMockedModules(): void {
  const evaluated = member(workerState(), 'evaluatedModules');
  const modules: unknown = evaluated['idToModuleMap'];
  if (!(modules instanceof Map)) throw new TypeError('vitest has no map of modules');
  for (const node of modules.values()) {
    if ('mockedModule' in Object(node.meta)) method(evaluated, 'invalidateModule')(node);
  }
}

const importCalls: ReadonlySet<PropertyKey> = new Set(['fetch', 'resolve']);

export function endLateImports(): void {
  const worker = workerState();
  const calls = member(worker, 'rpc');
  Reflect.set(
    worker,
    'rpc',
    new Proxy(calls, {
      get: (target, name) =>
        importCalls.has(name) ? () => new Promise(() => {}) : Reflect.get(target, name),
    }),
  );
  method(
    calls,
    '$rejectPendingCalls',
  )(({ reject }: { readonly reject: (error: Error) => void }) => {
    reject(new Error('The run ended before this call'));
  });
}

export function forgetLateImports(): void {
  const { moduleRunner } = member(globalThis, '__vitest_mocker__');
  const imports: unknown = Reflect.get(Object(moduleRunner), 'concurrentModuleNodePromises');
  if (!(imports instanceof Map)) throw new TypeError('vitest has no map of started imports');
  imports.clear();
}
