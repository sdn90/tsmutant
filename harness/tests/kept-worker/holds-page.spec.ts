import { expect, it, vi } from 'vitest';

const heavyPage = (): unknown[] => new Array(500_000).fill(document.body);

it('leaves a test double that holds the page', () => {
  const double = vi.fn();
  double(heavyPage());
  expect(double).toHaveBeenCalledTimes(1);
});

it('leaves a matcher that holds the page', () => {
  const page = heavyPage();
  expect.extend({ toHoldThePage: () => ({ pass: page.length > 0, message: () => '' }) });
  expect('toHoldThePage' in expect(1)).toBe(true);
});
