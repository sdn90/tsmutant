import { inject } from 'vitest';

const round = inject('round');
if (round % 5 === 0) throw new Error(`no rates in round ${round}`);

export const rate = (): number => round;
export const table = { base: (): number => round * 2 };
