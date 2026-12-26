import { it } from 'vitest';

const addresses = Array.from({ length: 500 }, (_, index) => `./src/rates.ts?import=${index}`);

async function importOneAfterTheOther(): Promise<void> {
  for (const address of addresses) await import(address).catch(() => {});
}

it('imports modules after the end of its run', () => {
  void importOneAfterTheOther();
});
