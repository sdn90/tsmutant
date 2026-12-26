import { ok } from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';

import { compareRandomRuns } from './kept-comparison.ts';
import { fixtureRoot, poolNames } from './kept-vitest.ts';

const root = process.env['TSMUTANT_CORPUS'];

test(
  'random runs of corpus spec files in a kept worker equal new workers',
  { skip: root === undefined && 'TSMUTANT_CORPUS is not set', concurrency: true },
  async (context) => {
    ok(root !== undefined);
    const specs = readdirSync(join(root, 'src/array'))
      .filter((name) => name.endsWith('.spec.ts'))
      .map((name) => join('src/array', name));
    ok(specs.length > 0);
    const setupFiles = [join(fixtureRoot, 'report-round.ts')];
    await Promise.all(
      poolNames.map((pool) =>
        context.test(pool, (inner) =>
          compareRandomRuns(inner, { root, pool, setupFiles }, specs, 200).then(() => {}),
        ),
      ),
    );
  },
);
