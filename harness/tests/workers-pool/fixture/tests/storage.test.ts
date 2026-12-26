import { env, exports } from 'cloudflare:workers';
import { expect, it } from 'vitest';

import { addOrder } from '../src/orders';

it('adds the first note', async () => {
  const response = await exports.default.fetch('https://fixture.test/notes?value=milk');
  expect(await response.json()).toBe(1);
  expect(await env.NOTES.get('note-1')).toBe('milk');
});

it('adds the first order', async () => {
  expect(await addOrder(env.ORDERS, 100)).toBe(99);
});

it('counts in a Durable Object', async () => {
  const counter = env.COUNTER.getByName('visits');
  expect(await counter.add(2)).toBe(4);
  expect(await counter.add(1)).toBe(6);
});
