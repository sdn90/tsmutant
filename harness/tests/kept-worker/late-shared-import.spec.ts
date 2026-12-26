import { it } from 'vitest';

const addresses = Array.from({ length: 500 }, (_, index) => `./src/rates.ts?shared=${index}`);

async function importUntilTheRunEnds(): Promise<void> {
  for (const address of addresses) await import(address);
}

it('imports a module of the next run after the end of its own run', () => {
  void importUntilTheRunEnds().catch(() => import('./src/rates.ts'));
});
