import { price } from '~lib/price';

vi.mock(import('~lib/price'), async (importOriginal) => {
  const actual = await importOriginal();
  return { price: vi.fn(actual.price) };
});

test('a spy calls the original module', async () => {
  expect(price(4)).toBe(8);
  expect(vi.isMockFunction(price)).toBe(true);
  const actual = await vi.importActual<typeof import('~lib/price')>('~lib/price');
  expect(actual.price(4)).toBe(8);
});
