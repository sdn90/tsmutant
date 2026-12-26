import type { TestProject } from 'vitest/node';
import { price } from '../src/lib/price';

declare module 'vitest' {
  export interface ProvidedContext {
    priceInGlobalSetup: number;
  }
}

export default ({ provide }: TestProject) => provide('priceInGlobalSetup', price(5));
