export type WorkerReuse =
  | { readonly kind: 'renewed for each run' }
  | { readonly kind: 'kept as it is' }
  | { readonly kind: 'new worker for each run'; readonly reason: string };

const renewedPools: ReadonlySet<string> = new Set(['forks', 'threads']);
const renewedEnvironments: ReadonlySet<string> = new Set(['node', 'jsdom', 'happy-dom']);

export const cloudflarePool = 'cloudflare-pool';

export function workerReuse(pool: string, environment: string): WorkerReuse {
  if (renewedPools.has(pool) && renewedEnvironments.has(environment)) {
    return { kind: 'renewed for each run' };
  }
  if (pool === 'vmForks') {
    return { kind: 'kept as it is' };
  }
  if (pool === cloudflarePool) {
    return {
      kind: 'new worker for each run',
      reason: 'a new workerd for each run keeps bindings, storage and global values apart',
    };
  }
  if (environment === 'node') return { kind: 'kept as it is' };
  return {
    kind: 'new worker for each run',
    reason: `the environment ${environment} cannot be made again in the pool ${pool}`,
  };
}
