import { getRawEnv } from '../observe/inputs.ts';
import { nextEventLoopTurn, now } from './clock.ts';

type Properties = ReadonlyMap<PropertyKey, PropertyDescriptor>;

export interface RealmFingerprint {
  readonly properties: readonly Properties[];
  readonly environment: Readonly<Record<string, string | undefined>>;
  readonly resources: ReadonlyMap<string, number>;
}

interface WatchedObject {
  readonly name: string;
  readonly object: object;
}

const watchedObjects: WatchedObject[] = [
  { name: 'globalThis', object: globalThis },
  { name: 'Object.prototype', object: Object.prototype },
  { name: 'Array.prototype', object: Array.prototype },
  { name: 'Function.prototype', object: Function.prototype },
];

export function watchObject(name: string, object: object): void {
  watchedObjects.push({ name, object });
}

function propertiesOf(object: object): Properties {
  const properties = new Map<PropertyKey, PropertyDescriptor>();
  for (const key of Reflect.ownKeys(object)) {
    const descriptor = Reflect.getOwnPropertyDescriptor(object, key);
    if (descriptor !== undefined) properties.set(key, descriptor);
  }
  return properties;
}

function activeResources(): ReadonlyMap<string, number> {
  const counts = new Map<string, number>();
  for (const resource of process.getActiveResourcesInfo()) {
    counts.set(resource, (counts.get(resource) ?? 0) + 1);
  }
  return counts;
}

export const takeFingerprint = (): RealmFingerprint => ({
  properties: watchedObjects.map(({ object }) => propertiesOf(object)),
  environment: { ...getRawEnv() },
  resources: activeResources(),
});

export function settleLazyGlobals(): void {
  takeFingerprint();
  void [process.stdout, process.stderr];
}

const isSameProperty = (
  left: PropertyDescriptor | undefined,
  right: PropertyDescriptor | undefined,
): boolean =>
  left !== undefined &&
  right !== undefined &&
  Object.is(left.value, right.value) &&
  left.get === right.get &&
  left.set === right.set &&
  left.writable === right.writable &&
  left.enumerable === right.enumerable &&
  left.configurable === right.configurable;

const isResetGlobalProperty = (
  object: object,
  descriptor: PropertyDescriptor | undefined,
): boolean =>
  object === globalThis &&
  descriptor !== undefined &&
  descriptor.value === undefined &&
  descriptor.writable === true &&
  descriptor.enumerable === true &&
  descriptor.configurable === true &&
  descriptor.get === undefined &&
  descriptor.set === undefined;

function restoreProperties(object: object, before: Properties): PropertyKey[] {
  const after = propertiesOf(object);
  const changed: PropertyKey[] = [];
  for (const [key, original] of before) {
    if (isSameProperty(original, after.get(key))) continue;
    changed.push(key);
    Reflect.defineProperty(object, key, original);
  }
  for (const [key, descriptor] of after) {
    if (before.has(key)) continue;
    Reflect.deleteProperty(object, key);
    if (!isResetGlobalProperty(object, descriptor)) changed.push(key);
  }
  return changed;
}

function restoreEnvironment(before: RealmFingerprint['environment']): string[] {
  const environment = getRawEnv();
  const after = { ...environment };
  const changed: string[] = [];
  for (const [name, original] of Object.entries(before)) {
    if (after[name] === original) continue;
    changed.push(name);
    environment[name] = original;
  }
  for (const name of Object.keys(after)) {
    if (name in before) continue;
    changed.push(name);
    delete environment[name];
  }
  return changed;
}

function resourcesOpenedSince(before: RealmFingerprint): string[] {
  return [...activeResources()]
    .filter(([resource, count]) => count > (before.resources.get(resource) ?? 0))
    .map(([resource]) => `${resource} is still open`);
}

const closingTimeMs = 50;

async function resourcesLeftOpen(before: RealmFingerprint): Promise<string[]> {
  const started = now();
  let open = resourcesOpenedSince(before);
  while (open.length > 0 && now() - started < closingTimeMs) {
    await nextEventLoopTurn();
    open = resourcesOpenedSince(before);
  }
  return open;
}

async function restoreRealm(before: RealmFingerprint): Promise<string[]> {
  const properties = watchedObjects.flatMap(({ name, object }, index) =>
    restoreProperties(object, before.properties[index] ?? new Map()).map(
      (key) => `${name}[${String(key)}] changed`,
    ),
  );
  const environment = restoreEnvironment(before.environment).map(
    (name) => `process.env.${name} changed`,
  );
  return [...properties, ...environment, ...(await resourcesLeftOpen(before))];
}

export class RealmGuard {
  #verified: RealmFingerprint | undefined;

  expectChanges(): void {
    this.#verified = undefined;
  }

  startRun(): () => Promise<string[]> {
    const before =
      this.#verified === undefined
        ? takeFingerprint()
        : { ...this.#verified, resources: activeResources() };
    this.#verified = undefined;
    return async () => {
      const differences = await restoreRealm(before);
      if (differences.length === 0) this.#verified = before;
      return differences;
    };
  }
}
