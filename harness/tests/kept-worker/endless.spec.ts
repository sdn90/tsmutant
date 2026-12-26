import { expect, inject, it } from 'vitest';

const block = (): never => {
  for (;;);
};
if (inject('round') === 2) block();

it('passes', () => {
  expect(inject('round')).toBeGreaterThan(0);
});

it('blocks in round 3', () => {
  if (inject('round') === 3) block();
});

it('ends its process in round 4', () => {
  if (inject('round') === 4) process.kill(process.pid, 'SIGKILL');
});

it('is slow in round 5', async () => {
  if (inject('round') === 5) await new Promise((resolve) => setTimeout(resolve, 300));
});

it('comes after the slow test', () => {});
