import { createRequire } from 'node:module';
import { expect, test } from 'vitest';

test('a package without a type is required and then imported', async () => {
  const required: unknown = createRequire(import.meta.url)('react');
  const { default: imported } = await import('react');
  expect(imported).toBe(required);
});
