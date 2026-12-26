import { inject } from 'vitest';

export const valueAtLoad = inject('tsmutantStartCheck').value;
export const uses = { count: 0 };
