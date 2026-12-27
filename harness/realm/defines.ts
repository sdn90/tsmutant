import { runInThisContext } from 'node:vm';

import type { ProjectSettings } from '../settings/project-settings.ts';
import { watchObject } from './fingerprint.ts';

function evaluateDefines(replaceDefines: ProjectSettings['replaceDefines']): object {
  const entries = replaceDefines.map(([key, value]) => `${JSON.stringify(key)}: ${value}`);
  try {
    return runInThisContext(`({${entries.sort().join(', ')}})`);
  } catch (error) {
    throw new Error(`Failed to load custom "defines": ${(error as Error).message}`);
  }
}

function setAtPath(path: string, value: unknown): void {
  const owners = path.split('.');
  const name = owners.pop()!;
  const target = owners.reduce<Record<string, any>>((owner, segment) => {
    if (!owner[segment]) {
      owner[segment] = {};
      watchObject(segment, owner[segment]);
    }
    return owner[segment];
  }, globalThis);
  target[name] = value;
}

function watchJson(name: string, value: unknown): void {
  if (typeof value !== 'object' || value === null) return;
  watchObject(name, value);
  for (const [key, nested] of Object.entries(value)) watchJson(`${name}.${key}`, nested);
}

export function installDefines({ defines, replaceDefines }: ProjectSettings): void {
  for (const [path, value] of Object.entries(evaluateDefines(replaceDefines))) {
    setAtPath(path, value);
  }
  for (const [name, value] of Object.entries(defines)) {
    Object.defineProperty(globalThis, name, {
      configurable: true,
      writable: true,
      enumerable: true,
      value,
    });
    watchJson(name, value);
  }
}
