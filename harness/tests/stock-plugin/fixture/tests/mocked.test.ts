import { total } from '@/checkout';

const { rates, price } = vi.hoisted(() => {
  const rates: number[] = [];
  for (const rate of [10, 20]) rates.push(rate);
  return { rates, price: vi.fn((amount: number) => amount * 100) };
});

vi.mock('@/lib/price', () => ({ price }));

test('uses the mocked price', () => {
  expect(rates).toEqual([10, 20]);
  expect(total([1])).toBe(103);
  expect(price).toHaveBeenCalledWith(1);
});
