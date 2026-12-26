import { describe, expect, it } from 'vitest';

describe('has an only', () => {
  it.only('runs', () => {});
  it('does not run', () => expect(1).toBe(2));
});
describe.only('is an only', () => {
  it('runs', () => {});
  describe('nested', () => it('runs', () => {}));
});
it('does not run', () => expect(1).toBe(2));
