import { resolve } from 'node:path';

import type { PoolWorker, TestProject } from 'vitest/node';

import { list, object, text } from '../../parse.ts';
import { cloudflarePool } from '../pool/worker-reuse.ts';

function modulesOfWorker(worker: unknown): readonly string[] {
  const { manifest } = object(object(worker, 'an auxiliary Worker')['config'], 'its config');
  const { modulesRoot, modules } = object(manifest, 'the manifest of an auxiliary Worker');
  const root = text(modulesRoot, 'manifest.modulesRoot');
  return Object.keys(object(modules, 'manifest.modules')).map((name) => resolve(root, name));
}

function modulesBesideVite(worker: PoolWorker): readonly string[] {
  const options = object(Reflect.get(worker, 'parsedPoolOptions'), 'the options of the Workers pool');
  const [, ...auxiliary] = list(object)(options['projectWorkers'], 'projectWorkers');
  return auxiliary.flatMap(modulesOfWorker);
}

export class AuxiliaryWorkers {
  readonly #modules = new Map<TestProject, readonly string[]>();
  readonly #observed = new Set<TestProject>();

  observe(project: TestProject): void {
    const { pool, poolRunner } = project.config;
    if (pool !== cloudflarePool || poolRunner === undefined || this.#observed.has(project)) return;
    this.#observed.add(project);
    project.config.poolRunner = {
      name: poolRunner.name,
      createPoolWorker: (options) => {
        const worker = poolRunner.createPoolWorker(options);
        const start = worker.start.bind(worker);
        worker.start = async () => {
          await start();
          this.#modules.set(project, modulesBesideVite(worker));
        };
        return worker;
      },
    };
  }

  modulesOf(project: TestProject): readonly string[] {
    return this.#modules.get(project) ?? [];
  }
}
