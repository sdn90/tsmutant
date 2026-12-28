import { existsSync } from 'node:fs';
import { join } from 'node:path';

import type { TestProject } from 'vitest/node';

import { vitestDirectory } from '../../vitest/location.ts';
import { loadForkAddon } from '../snapshot/fork.ts';
import { OwnedForkPool } from './fork-pool.ts';

export const cloudflarePool = 'cloudflare-pool';

export type PoolChoice =
  | { readonly kind: 'owned-fork'; readonly pool: OwnedForkPool }
  | { readonly kind: 'stock'; readonly reason: string; readonly vitest: 'usable' | 'stuck' };

export async function choosePool(project: TestProject): Promise<PoolChoice> {
  const { config } = project;
  if (config.pool === cloudflarePool) {
    return {
      kind: 'stock',
      reason: 'a new workerd for each run keeps bindings, storage and global values apart',
      vitest: 'usable',
    };
  }
  if (config.pool !== 'forks') {
    return {
      kind: 'stock',
      reason: `the pool ${config.pool} cannot use the owned fork worker`,
      vitest: 'usable',
    };
  }
  if (process.platform === 'win32' || loadForkAddon() === null) {
    return {
      kind: 'stock',
      reason: 'fork snapshots are unavailable in this environment',
      vitest: 'usable',
    };
  }
  const distPath = join(vitestDirectory(config.root), 'dist');
  if (!existsSync(join(distPath, 'worker.js'))) {
    return {
      kind: 'stock',
      reason: 'installed vitest does not export worker.js',
      vitest: 'usable',
    };
  }
  const pool = new OwnedForkPool(project.vitest);
  Object.assign(config, { pool: pool.name, poolRunner: pool });
  return { kind: 'owned-fork', pool };
}
