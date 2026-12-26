import { price } from '@/lib/price';
import { tax } from '~lib/tax';

export function total(amounts: readonly number[]): number {
  let sum = 0;
  for (const amount of amounts) sum += tax(price(amount));
  return sum;
}
