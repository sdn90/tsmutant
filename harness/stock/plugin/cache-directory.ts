import { join } from 'node:path';

import type { Plugin } from 'vite';
import type {} from 'vitest/config';

import type { InstalledVitest } from '../installed-vitest.ts';

export const cacheDirectoryOutsideProject = (
  directory: string,
  { majorVersion }: InstalledVitest,
): Plugin => ({
  name: 'tsmutant:cache-directory',
  enforce: 'pre',
  config: {
    order: 'post',
    handler(config) {
      const test = (config.test ??= {});
      config.cacheDir = directory;
      if (test.cache !== false) delete test.cache;
      const cache = { fsModuleCachePath: join(directory, 'transformed') };
      if (majorVersion >= 5) Object.assign(test, cache);
      else test.experimental = { ...test.experimental, ...cache };
    },
  },
});
