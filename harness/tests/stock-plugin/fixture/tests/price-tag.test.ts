import { priceTag } from '../src/Price';

test('a comment selects the JSX factory', () => {
  expect(priceTag(3)).toEqual(['strong', 3]);
});
