import { beforeEach, inject } from 'vitest';

beforeEach(({ task }) => {
  Object.assign(task.meta, { round: inject('round') });
});
