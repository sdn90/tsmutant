export class MalformedInput extends Error {
  override name = 'MalformedInput';
}

export type JsonObject = Readonly<Record<string, unknown>>;

type Parse<T> = (value: unknown, path: string) => T;

function malformed(path: string, expected: string): never {
  throw new MalformedInput(`${path}: expected ${expected}`);
}

export const object: Parse<JsonObject> = (value, path) =>
  typeof value === 'object' && value !== null && !Array.isArray(value)
    ? (value as JsonObject)
    : malformed(path, 'an object');

export const text: Parse<string> = (value, path) =>
  typeof value === 'string' ? value : malformed(path, 'a string');

export const flag: Parse<boolean> = (value, path) =>
  typeof value === 'boolean' ? value : malformed(path, 'a boolean');

export const count: Parse<number> = (value, path) =>
  Number.isSafeInteger(value) && (value as number) >= 0
    ? (value as number)
    : malformed(path, 'a whole number that is not negative');

export const positive: Parse<number> = (value, path) =>
  count(value, path) > 0 ? (value as number) : malformed(path, 'a whole number above 0');

export function list<T>(parse: Parse<T>): Parse<readonly T[]> {
  return (value, path) =>
    Array.isArray(value)
      ? value.map((item, index) => parse(item, `${path}[${index}]`))
      : malformed(path, 'a list');
}

export function oneOf<const T extends string>(...choices: readonly T[]): Parse<T> {
  return (value, path) =>
    choices.find((choice) => choice === value) ?? malformed(path, choices.join(' or '));
}

export function json(source: string, path: string): unknown {
  try {
    return JSON.parse(source);
  } catch {
    return malformed(path, 'a JSON document');
  }
}
