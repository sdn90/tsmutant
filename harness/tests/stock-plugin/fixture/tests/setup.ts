import { vi } from 'vitest';
import { price } from '../src/lib/price';

vi.hoisted(() => {
  for (const name of ['first', 'second']) process.env[`SETUP_${name}`] = name;
});

declare global {
  var priceInSetup: number;
}

globalThis.priceInSetup = price(1);
