import type { MutantId } from '../protocol.ts';

export const OBSERVED = Symbol.for('tsmutant.observed');

export type FieldMutant = readonly [key: string, id: MutantId, replacement: unknown];

export interface ObservationHost {
  readonly record: boolean;
  readonly active: MutantId | 0;
  readonly defer: (...ids: MutantId[]) => void;
  readonly observe: (...ids: MutantId[]) => void;
}

interface CarrierMeta {
  readonly target: Record<PropertyKey, unknown>;
  readonly fields: Map<string, readonly (readonly [MutantId, unknown])[]>;
  readonly wholeIds: readonly MutantId[];
  readonly host: ObservationHost;
}

let pausedDepth = 0;

export function withoutObserving<T>(work: () => T): T {
  pausedDepth += 1;
  try {
    return work();
  } finally {
    pausedDepth -= 1;
  }
}

const carrierMetaOf = (value: unknown): CarrierMeta | undefined => {
  if (typeof value !== 'object' || value === null) return undefined;
  return (value as Record<symbol, CarrierMeta | undefined>)[OBSERVED];
};

function groupFields(
  entries: readonly FieldMutant[],
): Map<string, readonly (readonly [MutantId, unknown])[]> {
  const grouped = new Map<string, (readonly [MutantId, unknown])[]>();
  for (const [key, id, replacement] of entries) {
    let list = grouped.get(key);
    if (list === undefined) {
      list = [];
      grouped.set(key, list);
    }
    list.push([id, replacement]);
  }
  return grouped;
}

function observeAll(meta: CarrierMeta): void {
  if (pausedDepth > 0 || !meta.host.record) return;
  if (meta.wholeIds.length > 0) meta.host.observe(...meta.wholeIds);
  for (const list of meta.fields.values()) {
    for (const [id] of list) meta.host.observe(id);
  }
}

export function observeLiteral<T extends Record<PropertyKey, unknown>>(
  target: T,
  fieldEntries: readonly FieldMutant[],
  wholeIds: readonly MutantId[],
  host: ObservationHost,
): T {
  const fields = groupFields(fieldEntries);
  const allIds: MutantId[] = [...wholeIds];
  for (const list of fields.values()) {
    for (const [id] of list) allIds.push(id);
  }
  if (allIds.length === 0) return target;

  if (host.record) {
    host.defer(...allIds);
  } else if (host.active !== 0 && wholeIds.includes(host.active)) {
    return {} as T;
  }

  const cachedReplacements = new Map<string, { readonly id: MutantId; readonly value: unknown }>();
  const meta: CarrierMeta = { target, fields, wholeIds, host };

  const activeValueFor = (key: string): { readonly found: boolean; readonly value?: unknown } => {
    const active = host.active;
    if (host.record || active === 0) return { found: false };
    const list = fields.get(key);
    if (list === undefined) return { found: false };
    const cached = cachedReplacements.get(key);
    if (cached !== undefined && cached.id === active) return { found: true, value: cached.value };
    for (const [id, make] of list) {
      if (id === active) {
        const value = typeof make === 'function' ? (make as () => unknown)() : make;
        cachedReplacements.set(key, { id, value });
        return { found: true, value };
      }
    }
    return { found: false };
  };

  const isWholeMutated = (): boolean =>
    !host.record && host.active !== 0 && wholeIds.includes(host.active);

  const materializeActive = (): void => {
    if (host.record || host.active === 0) return;
    if (isWholeMutated()) {
      for (const key of Reflect.ownKeys(target)) Reflect.deleteProperty(target, key);
      return;
    }
    const record: Record<PropertyKey, unknown> = target;
    for (const key of fields.keys()) {
      const replacement = activeValueFor(key);
      if (replacement.found) {
        record[key] = replacement.value;
      }
    }
  };

  return new Proxy(target, {
    get(obj, prop, receiver) {
      if (prop === OBSERVED) return meta;
      if (isWholeMutated()) return Reflect.get(Object.prototype, prop, receiver);
      if (typeof prop === 'string') {
        if (pausedDepth === 0 && host.record) {
          if (wholeIds.length > 0) host.observe(...wholeIds);
          const list = fields.get(prop);
          if (list !== undefined) {
            for (const [id] of list) host.observe(id);
          }
        } else {
          const replacement = activeValueFor(prop);
          if (replacement.found) return replacement.value;
        }
      } else {
        observeAll(meta);
      }
      return Reflect.get(obj, prop, receiver);
    },
    has(obj, prop) {
      observeAll(meta);
      if (isWholeMutated()) return prop in Object.prototype;
      materializeActive();
      return Reflect.has(obj, prop);
    },
    ownKeys(obj) {
      observeAll(meta);
      if (isWholeMutated()) return [];
      materializeActive();
      return Reflect.ownKeys(obj);
    },
    getOwnPropertyDescriptor(obj, prop) {
      observeAll(meta);
      if (isWholeMutated()) return undefined;
      materializeActive();
      return Reflect.getOwnPropertyDescriptor(obj, prop);
    },
    set(obj, prop, value, receiver) {
      observeAll(meta);
      if (isWholeMutated()) materializeActive();
      if (typeof prop === 'string') {
        fields.delete(prop);
        cachedReplacements.delete(prop);
      }
      return Reflect.set(obj, prop, value, receiver);
    },
    deleteProperty(obj, prop) {
      observeAll(meta);
      if (typeof prop === 'string') {
        fields.delete(prop);
        cachedReplacements.delete(prop);
      }
      return Reflect.deleteProperty(obj, prop);
    },
    defineProperty(obj, prop, descriptor) {
      observeAll(meta);
      if (typeof prop === 'string') {
        fields.delete(prop);
        cachedReplacements.delete(prop);
      }
      return Reflect.defineProperty(obj, prop, descriptor);
    },
    setPrototypeOf(obj, proto) {
      observeAll(meta);
      return Reflect.setPrototypeOf(obj, proto);
    },
    preventExtensions(obj) {
      observeAll(meta);
      materializeActive();
      return Reflect.preventExtensions(obj);
    },
    isExtensible(obj) {
      observeAll(meta);
      return Reflect.isExtensible(obj);
    },
  });
}

export function spreadObserved(
  host: ObservationHost,
  ...sources: readonly unknown[]
): Record<PropertyKey, unknown> {
  let hasObserved = false;
  for (const source of sources) {
    if (carrierMetaOf(source) !== undefined) {
      hasObserved = true;
      break;
    }
  }
  const merged: Record<PropertyKey, unknown> = {};
  if (!hasObserved) {
    for (const source of sources) {
      if (source !== null && source !== undefined) Object.assign(merged, source);
    }
    return merged;
  }

  const mergedFields = new Map<string, readonly (readonly [MutantId, unknown])[]>();
  const mergedWholeIds = new Set<MutantId>();

  for (const source of sources) {
    if (source === null || source === undefined) continue;
    const meta = carrierMetaOf(source);
    if (meta !== undefined) {
      if (!host.record && host.active !== 0 && meta.wholeIds.includes(host.active)) {
        continue;
      }
      for (const id of meta.wholeIds) mergedWholeIds.add(id);
      for (const key of Object.keys(meta.target)) {
        merged[key] = meta.target[key];
        const list = meta.fields.get(key);
        if (list !== undefined) mergedFields.set(key, list);
        else mergedFields.delete(key);
      }
    } else {
      const obj = Object(source) as Record<PropertyKey, unknown>;
      for (const key of Object.keys(obj)) {
        merged[key] = obj[key];
        mergedFields.delete(key);
      }
    }
  }

  const entries: FieldMutant[] = [];
  for (const [key, list] of mergedFields) {
    for (const [id, make] of list) entries.push([key, id, make]);
  }
  if (entries.length === 0 && mergedWholeIds.size === 0) return merged;
  return observeLiteral(merged, entries, [...mergedWholeIds], host);
}

const isPlainObject = (value: unknown): value is Record<PropertyKey, unknown> => {
  if (typeof value !== 'object' || value === null) return false;
  const proto = Object.getPrototypeOf(value) as unknown;
  return proto === Object.prototype || proto === null;
};

function rewrapCloned(
  source: unknown,
  clone: unknown,
  seen: WeakMap<object, unknown>,
): unknown {
  if (typeof source !== 'object' || source === null || typeof clone !== 'object' || clone === null) {
    return clone;
  }
  if (seen.has(source)) return seen.get(source);

  const meta = carrierMetaOf(source);
  const rawSource = meta !== undefined ? meta.target : (source as Record<PropertyKey, unknown>);

  if (Array.isArray(rawSource) && Array.isArray(clone)) {
    seen.set(source, clone);
    for (let i = 0; i < rawSource.length; i += 1) {
      clone[i] = rewrapCloned(rawSource[i], clone[i], seen);
    }
    return clone;
  }

  if (!isPlainObject(rawSource) || !isPlainObject(clone)) {
    seen.set(source, clone);
    return clone;
  }

  const targetClone = clone as Record<PropertyKey, unknown>;
  seen.set(source, targetClone);
  for (const key of Object.keys(rawSource)) {
    targetClone[key] = rewrapCloned(rawSource[key], targetClone[key], seen);
  }

  if (meta === undefined) return targetClone;
  const entries: FieldMutant[] = [];
  for (const [key, list] of meta.fields) {
    for (const [id, make] of list) entries.push([key, id, make]);
  }
  const wrapped = observeLiteral(targetClone, entries, meta.wholeIds, meta.host);
  seen.set(source, wrapped);
  return wrapped;
}

function unwrapForClone(value: unknown, seen: WeakMap<object, unknown>): unknown {
  if (typeof value !== 'object' || value === null) return value;
  if (seen.has(value)) return seen.get(value);

  const meta = carrierMetaOf(value);
  const raw = meta !== undefined ? meta.target : (value as Record<PropertyKey, unknown>);

  if (Array.isArray(raw)) {
    const out: unknown[] = [];
    seen.set(value, out);
    for (let i = 0; i < raw.length; i += 1) {
      out[i] = unwrapForClone(raw[i], seen);
    }
    return out;
  }

  if (!isPlainObject(raw)) {
    seen.set(value, value);
    return value;
  }

  const out: Record<PropertyKey, unknown> = {};
  seen.set(value, out);
  for (const key of Object.keys(raw)) {
    out[key] = unwrapForClone(raw[key], seen);
  }
  return out;
}

const patchedBuiltins = Symbol.for('tsmutant.copyBuiltinsPatched');

export function patchCopyBuiltins(): void {
  const globalRecord = globalThis as Record<PropertyKey, unknown>;
  if (globalRecord[patchedBuiltins] === true) return;
  globalRecord[patchedBuiltins] = true;

  const originalStructuredClone = globalThis.structuredClone;
  if (typeof originalStructuredClone === 'function') {
    globalThis.structuredClone = function structuredClone<T>(
      value: T,
      options?: Parameters<typeof originalStructuredClone>[1],
    ): T {
      if (options?.transfer !== undefined && options.transfer.length > 0) {
        return originalStructuredClone(value, options);
      }
      const cloned = withoutObserving(() => {
        const plain = unwrapForClone(value, new WeakMap());
        return originalStructuredClone(plain, options);
      });
      return rewrapCloned(value, cloned, new WeakMap()) as T;
    };
  }
}
