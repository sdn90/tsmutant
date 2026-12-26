import { it } from 'vitest';

import { roundAtLoad } from './src/basket.ts';
import { runsOfProcess } from './src/process-runs.ts';

it('reports its worker', ({ task }) => {
  Object.assign(task.meta, {
    roundAtLoad,
    evaluations: runsOfProcess,
    rssMb: Math.round(process.memoryUsage().rss / 2 ** 20),
  });
});
