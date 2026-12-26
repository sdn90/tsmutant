import { expect, inject, it } from 'vitest';

const parity = inject('round') % 2 === 0 ? 'even' : 'odd';

it('matches the stored snapshot in an even round', () => {
  expect({ parity }).toMatchSnapshot();
});

it('matches the inline snapshot in an odd round', () => {
  expect(parity).toMatchInlineSnapshot(`"odd"`);
});

it('has no stored snapshot in each third round', () => {
  if (inject('round') % 3 === 0) expect(parity).toMatchSnapshot();
});
