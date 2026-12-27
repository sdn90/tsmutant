import { count, flag, json, list, object, oneOf, positive, text } from '../parse.ts';
import type { JsonObject } from '../parse.ts';

export type Replacement = readonly [expression: string, replacement: string];

export interface ProjectSettings {
  readonly environment: string;
  readonly globals: boolean;
  readonly unsupported: readonly string[];
  readonly testTimeout: number;
  readonly hookTimeout: number;
  readonly maxConcurrency: number;
  readonly hookOrder: 'stack' | 'list';
  readonly setupFiles: readonly string[];
  readonly setupFileOrder: 'list' | 'parallel';
  readonly passWithNoTests: boolean;
  readonly env: Readonly<Record<string, string>>;
  readonly envDefines: Readonly<Record<string, string>>;
  readonly defines: JsonObject;
  readonly replaceDefines: readonly Replacement[];
  readonly runnerConfig: JsonObject;
}

const variables = (value: unknown, path: string): Readonly<Record<string, string>> =>
  Object.fromEntries(
    Object.entries(object(value, path)).map(([name, variable]) => [
      name,
      text(variable, `${path}.${name}`),
    ]),
  );

function replacement(value: unknown, path: string): Replacement {
  const [expression, replacedBy] = list(text)(value, path);
  return [text(expression, `${path}[0]`), text(replacedBy, `${path}[1]`)];
}

export function parseProjectSettings(source: string): ProjectSettings {
  const settings = object(json(source, 'settings'), 'settings');
  return {
    environment: text(settings['environment'], 'settings.environment'),
    globals: flag(settings['globals'] ?? false, 'settings.globals'),
    unsupported: list(text)(settings['unsupported'], 'settings.unsupported'),
    testTimeout: count(settings['testTimeout'], 'settings.testTimeout'),
    hookTimeout: count(settings['hookTimeout'], 'settings.hookTimeout'),
    maxConcurrency: positive(settings['maxConcurrency'], 'settings.maxConcurrency'),
    hookOrder: oneOf('stack', 'list')(settings['hookOrder'], 'settings.hookOrder'),
    setupFiles: list(text)(settings['setupFiles'] ?? [], 'settings.setupFiles'),
    setupFileOrder: oneOf('list', 'parallel')(
      settings['setupFileOrder'] ?? 'list',
      'settings.setupFileOrder',
    ),
    passWithNoTests: flag(settings['passWithNoTests'], 'settings.passWithNoTests'),
    env: variables(settings['env'], 'settings.env'),
    envDefines: variables(settings['envDefines'] ?? {}, 'settings.envDefines'),
    defines: object(settings['defines'] ?? {}, 'settings.defines'),
    replaceDefines: list(replacement)(settings['replaceDefines'] ?? [], 'settings.replaceDefines'),
    runnerConfig: object(settings['runnerConfig'], 'settings.runnerConfig'),
  };
}
