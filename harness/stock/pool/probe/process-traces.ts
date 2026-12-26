import { createRequire } from 'node:module';

const traceName = 'tsmutantTrace';
const page = (): { innerHTML: string } | undefined =>
  Reflect.get(Object(Reflect.get(globalThis, 'document')), 'body');

const loadPackage = createRequire(import.meta.url);

export function findAndLeaveTraces(): object {
  const { visit }: typeof import('./visits.ts') = loadPackage('./visits.ts');
  const body = page();
  const found = {
    visits: visit(),
    page: body?.innerHTML,
    global: Reflect.get(globalThis, traceName),
    prototype: Reflect.get([], traceName),
    variable: process.env[traceName],
  };
  if (body !== undefined) body.innerHTML = '<p>trace</p>';
  Reflect.set(globalThis, traceName, 1);
  Reflect.set(Array.prototype, traceName, 1);
  process.env[traceName] = '1';
  return found;
}
