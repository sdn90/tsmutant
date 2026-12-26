import { DurableObject } from 'cloudflare:workers';

import { doubled } from './doubled';
import { price } from './price';
import { addNote } from './notes';
import { shippingRate } from './rates';

export class Counter extends DurableObject {
  async add(amount: number): Promise<number> {
    const total = ((await this.ctx.storage.get<number>('total')) ?? 0) + doubled(amount);
    await this.ctx.storage.put('total', total);
    return total;
  }
}

export default {
  async fetch(request: Request, env: { readonly NOTES: KVNamespace }): Promise<Response> {
    const { pathname, searchParams } = new URL(request.url);
    const value = searchParams.get('value') ?? '';
    if (pathname === '/price') return Response.json(price(Number(value)));
    if (pathname === '/shipping') return Response.json(shippingRate);
    if (pathname === '/notes') return Response.json(await addNote(env.NOTES, value));
    return new Response('not found', { status: 404 });
  },
};
