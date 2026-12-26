import { isMainThread } from 'node:worker_threads';

import { expect, it, vi } from 'vitest';

import { visit as visitThroughRequire } from './packages/requires-es-module.cjs';
import { visit as visitUntyped } from './packages/requires-untyped.cjs';
import { address, visit } from './packages/visits.mjs';

const host = globalThis as { leftBehind?: number; stubbed?: number };

it('leaves a global value', () => {
  expect(host.leftBehind).toBeUndefined();
  host.leftBehind = 1;
});

it('leaves a stubbed global', () => {
  expect(host.stubbed).toBeUndefined();
  vi.stubGlobal('stubbed', 1);
});

it('leaves an environment variable', () => {
  expect(process.env['LEFT_BEHIND']).toBeUndefined();
  process.env['LEFT_BEHIND'] = '1';
});

it('leaves a changed prototype', () => {
  expect('leftBehind' in Array.prototype).toBe(false);
  Object.assign(Array.prototype, { leftBehind: 1 });
});

it('leaves state in an external package', () => {
  expect(visit()).toBe(1);
  expect(visitThroughRequire()).toBe(2);
  expect(visitUntyped()).toBe(1);
  expect(address).toMatch(/packages\/visits\.mjs$/);
});

it('leaves a process that ends in an error', () => {
  expect(() => process.exit()).toThrow('process.exit unexpectedly called');
});

it('leaves a matcher', () => {
  expect('toBeLeftBehind' in expect(1)).toBe(false);
  expect.extend({ toBeLeftBehind: () => ({ pass: true, message: () => '' }) });
});

it('leaves a listener that hides errors', () => {
  expect(process.listenerCount('unhandledRejection')).toBe(1);
  process.on('unhandledRejection', () => {});
});

it('leaves a changed directory', () => {
  expect(process.cwd()).not.toBe(import.meta.dirname);
  if (isMainThread) process.chdir(import.meta.dirname);
});

it('leaves a fake clock', () => {
  expect(vi.isFakeTimers()).toBe(false);
  vi.useFakeTimers();
});
