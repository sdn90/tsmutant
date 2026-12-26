import { inject } from 'vitest';

export const roundAtLoad = inject('round');
export const items: string[] = [`loaded in round ${roundAtLoad}`];
export let ticks = 0;

setInterval(() => {
  ticks += 1;
}, 1);

export function add(item: string): number {
  if (roundAtLoad % 3 === 0) return items.length;
  return items.push(item);
}
