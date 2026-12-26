import { afterAll } from 'vitest';

afterAll(({}, suite) => {
  Object.assign(suite.file.meta, { rssMb: Math.round(process.memoryUsage().rss / 2 ** 20) });
});
