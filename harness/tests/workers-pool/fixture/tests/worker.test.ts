import { exports } from 'cloudflare:workers';
import { expect, it } from 'vitest';

const get = async (path: string): Promise<unknown> =>
  (await exports.default.fetch(`https://fixture.test${path}`)).json();

it('serves a price', async () => {
  expect(await get('/price?value=2')).toBe(6);
  expect(await get('/price?value=10')).toBe(20);
});

it('serves the shipping rate', async () => {
  expect(await get('/shipping')).toBe(5);
});

it('rejects an unknown path', async () => {
  const { status } = await exports.default.fetch('https://fixture.test/none');
  expect(status).toBe(404);
});
