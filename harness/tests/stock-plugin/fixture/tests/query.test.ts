import source from '@/lib/price?raw';
import { price } from '@/lib/price?again';

test('a module with another query runs its code', () => {
  expect(price(4)).toBe(8);
});

test('the raw text is the text on disk', () => {
  expect(source).toBe(
    'export function price(amount: number): number {\n  return amount * 2;\n}\n',
  );
});
