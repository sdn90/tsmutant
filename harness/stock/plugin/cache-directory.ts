import { join } from 'node:path';

import type { Plugin } from 'vite';
import type {} from 'vitest/config';

export const cacheDirectoryOutsideProject = (directory: string): Plugin => ({
  name: 'tsmutant:cache-directory',
  enforce: 'pre',
  config: {
    order: 'post',
    handler(config) {
      const test = (config.test ??= {});
      config.cacheDir = directory;
      if (test.cache !== false) delete test.cache;
      test.experimental = {
        ...test.experimental,
        fsModuleCachePath: join(directory, 'transformed'),
      };
    },
  },
});
