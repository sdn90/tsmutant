import { isDeepStrictEqual } from 'node:util';

import type { JsonObject } from '../parse.ts';
import type { ProjectSettings, Replacement } from './project-settings.ts';

type Define = Readonly<Record<string, unknown>>;
type SettingsOfDefines = Pick<ProjectSettings, 'defines' | 'replaceDefines' | 'envDefines'>;

const nodeEnvironment = 'process.env.NODE_ENV';
const metaEnvironment = /^import\.meta\.env(?:\.|$)/;
const wholeImportMeta = /^import\.meta(?:\.\*)?$/;
const environmentVariable = /^(?:process|import\.meta)\.env\.(.+)$/;

const survivesJson = (value: unknown): boolean => {
  try {
    return isDeepStrictEqual(JSON.parse(JSON.stringify(value)), value);
  } catch {
    return false;
  }
};

function replacementText(value: unknown): string | undefined {
  if (value === undefined) return 'undefined';
  try {
    return typeof value === 'string' ? value : JSON.stringify(value);
  } catch {
    return undefined;
  }
}

function replacementOf([key, value]: readonly [string, unknown]): Replacement | undefined {
  const text = replacementText(value);
  return text === undefined || wholeImportMeta.test(key) ? undefined : [key, text];
}

const isReplacedByVite = ([key, value]: readonly [string, unknown]): boolean =>
  !metaEnvironment.test(key) && !(key === nodeEnvironment && value === nodeEnvironment);

export class ProjectDefine {
  readonly #define: Define;
  readonly #keys: readonly string[];

  constructor(define: Define = {}) {
    this.#define = define;
    this.#keys = Object.keys(define);
  }

  variablesSetByVitest(): Readonly<Record<string, string>> {
    const names = this.#keys
      .filter((key) => !(key in this.#define))
      .flatMap((key) => environmentVariable.exec(key)?.[1] ?? []);
    return Object.fromEntries(names.map((name) => [name, process.env[name] ?? '']));
  }
}

export function settingsOfDefines(
  project: ProjectDefine,
  globals: JsonObject,
  define: Define,
): { readonly settings: SettingsOfDefines; readonly unsupported: readonly string[] } {
  const defines = Object.entries(globals);
  const kept = defines.filter(([, value]) => survivesJson(value));
  const replaced = Object.entries(define).filter(isReplacedByVite);
  const replaceDefines = replaced.flatMap((entry) => {
    const replacement = replacementOf(entry);
    return replacement === undefined ? [] : [replacement];
  });
  return {
    settings: {
      defines: Object.fromEntries(kept),
      replaceDefines,
      envDefines: project.variablesSetByVitest(),
    },
    unsupported: [
      ...(kept.length < defines.length ? ['defines'] : []),
      ...(replaceDefines.length < replaced.length ? ['define'] : []),
    ],
  };
}
