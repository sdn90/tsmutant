import { count, flag, json, list, object, oneOf, positive, text } from '../parse.ts';
import type { JsonObject } from '../parse.ts';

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
  readonly runnerConfig: JsonObject;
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
    env: Object.fromEntries(
      Object.entries(object(settings['env'], 'settings.env')).map(([name, value]) => [
        name,
        text(value, `settings.env.${name}`),
      ]),
    ),
    runnerConfig: object(settings['runnerConfig'], 'settings.runnerConfig'),
  };
}
