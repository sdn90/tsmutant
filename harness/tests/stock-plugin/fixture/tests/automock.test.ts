import { tax } from '~lib/tax';

vi.mock('~lib/tax');

test('an automock returns undefined', () => {
  expect(tax(1)).toBeUndefined();
  vi.mocked(tax).mockReturnValue(7);
  expect(tax(1)).toBe(7);
});
