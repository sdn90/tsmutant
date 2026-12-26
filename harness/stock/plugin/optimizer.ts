import { createRequire } from 'node:module';
import { join } from 'node:path';

import type { Plugin } from 'vite';

export const projectModulesOutsideOptimizer = (
  isInProject: (viteId: string) => boolean,
): Plugin => ({
  name: 'tsmutant:optimizer',
  enforce: 'pre',
  configResolved: {
    order: 'post',
    async handler(config) {
      const resolve = config.createResolver({ asSrc: false, scan: true });
      const isProjectModule = async (specifier: string, ssr: boolean): Promise<boolean> => {
        const names = specifier.split('>').map((name) => name.trim());
        const target = names.pop()!;
        const importer = names.reduce(
          (from, name) => createRequire(from).resolve(name),
          join(config.root, 'package.json'),
        );
        const id = await resolve(target, importer, false, ssr);
        return id !== undefined && isInProject(id);
      };
      await Promise.all(
        Object.entries(config.environments).map(async ([name, { optimizeDeps }]) => {
          const included = optimizeDeps.include ?? [];
          const inProject = await Promise.all(
            included.map((specifier) => isProjectModule(specifier, name !== 'client')),
          );
          optimizeDeps.include = included.filter((_, index) => !inProject[index]);
        }),
      );
    },
  },
});
