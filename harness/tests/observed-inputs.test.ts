import { deepEqual, equal } from 'node:assert/strict';
import { mkdirSync, mkdtempSync, realpathSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { after, test } from 'node:test';
import { pathToFileURL } from 'node:url';

import {
  addObservedInputs,
  getRawEnv,
  installInputObserver,
  joinObservedInputs,
  pauseObservedInputs,
  startObservingInputs,
  takeObservedInputs,
} from '../observe/inputs.ts';
import type { ObservedInputs } from '../protocol.ts';
import { RealmGuard } from '../realm/fingerprint.ts';
import { startFixture } from './fixture-project.ts';

const directory = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-inputs-')));
const root = join(directory, 'project');
const outside = join(directory, 'outside.txt');
after(() => rmSync(directory, { recursive: true, force: true }));

function write(name: string, text: string): string {
  const path = join(root, name);
  mkdirSync(dirname(path), { recursive: true });
  writeFileSync(path, text);
  return path;
}

write('age.txt', '18');
write('data/deep/one.txt', '1');
write('build/module.js', '');
write('node_modules/tool/package.json', '{ "name": "tool", "main": "index.js" }');
writeFileSync(outside, 'secret');
symlinkSync(outside, join(root, 'escape.txt'));
installInputObserver({ projectRoot: root, ignoredDirs: [join(root, 'build')] });
process.chdir(root);

let modules = 0;
async function load(source: string): Promise<() => unknown> {
  modules += 1;
  const path = write(`probe-${modules}.mjs`, source);
  const { default: run } = await import(pathToFileURL(path).href);
  return run;
}

async function inputsOf(body: string, imports = ''): Promise<ObservedInputs> {
  const run = await load(`${imports}\nexport default async () => { ${body} };`);
  startObservingInputs();
  await run();
  return takeObservedInputs();
}

const nothing = joinObservedInputs();
const reads = (...fsReads: string[]): ObservedInputs => ({ ...nothing, fsReads });
const effect = (externalEffect: string): ObservedInputs => ({ ...nothing, externalEffect });

test('each way to ask for 1 variable gives its name', async () => {
  const observed = await inputsOf(
    `process.env.BY_NAME; 'BY_IN' in process.env; env.BY_IMPORT;
     Object.hasOwn(process.env, 'BY_OWN'); const { BY_PATTERN } = process.env;`,
    `import { env } from 'node:process';`,
  );
  const envKeys = ['BY_IMPORT', 'BY_IN', 'BY_NAME', 'BY_OWN', 'BY_PATTERN'];
  deepEqual(observed, { ...nothing, envKeys });
});

test('a list of the variables depends on the whole environment', async () => {
  for (const body of [
    'Object.keys(process.env)',
    '({ ...process.env })',
    'for (const name in process.env) break',
    'JSON.stringify(process.env)',
  ]) {
    equal((await inputsOf(body)).envAll, true, body);
  }
});

test('the environment proxy behaves as the environment of Node', async () => {
  const run = await load(`export default () => {
    process.env.TSMUTANT_NUMBER = 5;
    const set = process.env.TSMUTANT_NUMBER;
    delete process.env.TSMUTANT_NUMBER;
    const own = process.env;
    process.env = { ONLY: '1' };
    const replaced = Object.keys(process.env);
    process.env = own;
    return [set, 'TSMUTANT_NUMBER' in process.env, replaced];
  }`);
  deepEqual(run(), ['5', false, ['ONLY']]);
});

test('the guard of the realm restores the environment and observes nothing', async () => {
  const guard = new RealmGuard();
  const change = await load(`export default () => { process.env.TSMUTANT_LEFT = '1'; };`);
  startObservingInputs();
  const restore = guard.startRun();
  change();
  const differences = await restore();
  deepEqual(differences, ['process.env.TSMUTANT_LEFT changed']);
  equal('TSMUTANT_LEFT' in getRawEnv(), false);
  deepEqual(takeObservedInputs(), nothing);
});

test('files of the project are observed through each module of Node that reads them', async () => {
  const observed = await inputsOf(
    `readFileSync('age.txt'); statSync(new URL('data', import.meta.url));
     await readFile(Buffer.from('data/deep/one.txt'));
     existsSync('absent.txt'); await stat('data/absent').catch(() => {});
     process.getBuiltinModule('fs').realpathSync.native('data/deep');`,
    `import { existsSync, readFileSync, statSync } from 'node:fs';
     import { readFile, stat } from 'node:fs/promises';`,
  );
  const expected = ['absent.txt', 'age.txt', 'data', 'data/absent', 'data/deep', 'data/deep/one.txt'];
  deepEqual(observed, reads(...expected));
});

test('a recursive list depends on each directory below', async () => {
  const observed = await inputsOf(
    `readdirSync('data', { recursive: true });`,
    `import { readdirSync } from 'node:fs';`,
  );
  deepEqual(observed, reads('data', 'data/deep'));
});

test('packages and ignored directories are not observed', async () => {
  const observed = await inputsOf(
    `readFileSync('node_modules/tool/package.json'); readFileSync('build/module.js');`,
    `import { readFileSync } from 'node:fs';`,
  );
  deepEqual(observed, nothing);
});

test('a module that Node loads is observed, and so are the files that it could load', async () => {
  write('data/settings.json', '{}');
  write('data/late.mjs', '');
  const required = await inputsOf(
    `const require = createRequire(import.meta.url);
     require('./data/settings');
     try { require.resolve('./absent/module'); } catch {}`,
    `import { createRequire } from 'node:module';`,
  );
  for (const path of ['data', 'data/settings', 'data/settings.json', 'absent', 'absent/module']) {
    equal(required.fsReads.includes(path), true, path);
  }
  const imported = await inputsOf(`await import('./data/late.mjs');`);
  equal(imported.fsReads.includes('data/late.mjs'), true);
});

test('a temporary directory of the run is private, and a link in it is not', async () => {
  const inScratch = (body: string): Promise<ObservedInputs> =>
    inputsOf(
      `const scratch = fs.mkdtempSync(join(fs.realpathSync(tmpdir()), 'tsmutant-scratch-'));
       try { const file = join(scratch, 'file'); ${body} }
       finally { fs.rmSync(scratch, { recursive: true }); }`,
      `import fs from 'node:fs';
       import { mkdtemp } from 'node:fs/promises';
       import { tmpdir } from 'node:os';
       import { join } from 'node:path';`,
    );
  const envKeys = ['TEMP', 'TMP', 'TMPDIR'];
  const files = `fs.writeFileSync(file, '1'); fs.readFileSync(file); fs.renameSync(file, file + '2');
    const inner = await mkdtemp(join(scratch, 'inner-')); fs.writeFileSync(join(inner, 'a'), '');`;
  deepEqual(await inScratch(files), { ...nothing, envKeys });
  const link = `fs.symlinkSync(${JSON.stringify(outside)}, file); fs.readFileSync(file);`;
  deepEqual(await inScratch(link), { ...effect('fs read outside project'), envKeys });
});

test('a read outside the project and each write are external effects', async () => {
  const file = JSON.stringify(outside);
  const absentOutside = `${outside}.absent`;
  for (const [body, expected] of [
    [`fs.readFileSync(${file});`, 'fs read outside project'],
    [`fs.readFileSync('escape.txt');`, 'fs read outside project'],
    [`fs.statSync(${file});`, 'fs read outside project'],
    [`fs.existsSync(${file});`, 'fs read outside project'],
    [`try { fs.readFileSync(${JSON.stringify(absentOutside)}); } catch {}`, 'fs read outside project'],
    [`fs.writeFileSync('written.txt', '');`, 'fs write'],
    [`fs.closeSync(fs.openSync('age.txt', 'r+'));`, 'fs write'],
    [`fs.closeSync(fs.openSync('age.txt', fs.constants.O_RDWR));`, 'fs write'],
    [`await fs.promises.mkdir('data', { recursive: true });`, 'fs write'],
  ] as const) {
    const observed = await inputsOf(body, `import fs from 'node:fs';`);
    equal(observed.externalEffect, expected, body);
  }
  const probed = await inputsOf(
    `fs.existsSync(${JSON.stringify(absentOutside)});
     try { fs.statSync(${JSON.stringify(absentOutside)}); } catch {}`,
    `import fs from 'node:fs';`,
  );
  deepEqual(probed, reads(absentOutside));
});

test('network, processes and machine values are external effects when the code uses them', async () => {
  const imports = `import { execFileSync, spawn } from 'node:child_process';
    import { lookup } from 'node:dns/promises';
    import { request } from 'node:http';
    import { connect, createServer } from 'node:net';
    import { EOL, cpus } from 'node:os';`;
  deepEqual(await inputsOf('[EOL, spawn, request];', imports), nothing);
  for (const [body, expected] of [
    [`await fetch('http://127.0.0.1:1').catch(() => {});`, 'fetch'],
    [`request('http://127.0.0.1:1').on('error', () => {}).destroy();`, 'http.request'],
    [`connect(1, '127.0.0.1').on('error', () => {}).destroy();`, 'net.connect'],
    [`createServer().listen(0).close();`, 'net.listen'],
    [`await lookup('localhost');`, 'dns.lookup'],
    [`execFileSync(process.execPath, ['--version']);`, 'child_process.execFileSync'],
    [`await new Promise((end) => spawn('true').on('close', end));`, 'child_process.spawn'],
    [`cpus();`, 'os.cpus'],
  ] as const) {
    equal((await inputsOf(body, imports)).externalEffect, expected, body);
  }
});

test('an environment file is an input', async () => {
  write('rules.env', 'TSMUTANT_RULE=yes');
  const observed = await inputsOf(
    `process.loadEnvFile('rules.env'); process.env.TSMUTANT_RULE; delete process.env.TSMUTANT_RULE;`,
  );
  deepEqual(observed, { ...reads('rules.env'), envKeys: ['TSMUTANT_RULE'] });
});

test('a database in a file is an input or a write', async () => {
  const observed = (body: string): Promise<ObservedInputs> =>
    inputsOf(body, `import { DatabaseSync } from 'node:sqlite';`);
  deepEqual(await observed(`new DatabaseSync(':memory:').close();`), nothing);
  const readOnly = `try { new DatabaseSync('data.db', { readOnly: true }); } catch {}`;
  deepEqual(await observed(readOnly), reads('data.db'));
  const inScratch = `try { new DatabaseSync('absent/data.db'); } catch {}`;
  deepEqual(await observed(inScratch), effect('fs write'));
});

test('paused work is not observed, and added inputs are', async () => {
  const run = await load(
    `import { readFileSync } from 'node:fs';
     export default () => { readFileSync('age.txt'); process.env.HIDDEN; };`,
  );
  startObservingInputs();
  pauseObservedInputs(run);
  deepEqual(takeObservedInputs(), nothing);
  addObservedInputs(reads('of-child.txt'));
  deepEqual(takeObservedInputs(), reads('of-child.txt'));
});

test('a second install does not hide or repeat an observation', async () => {
  const before = process.env;
  installInputObserver({ projectRoot: root, ignoredDirs: [join(root, 'build')] });
  equal(process.env, before);
  const observed = await inputsOf(
    `readFileSync('age.txt'); process.env.AGAIN;`,
    `import { readFileSync } from 'node:fs';`,
  );
  deepEqual(observed, { ...reads('age.txt'), envKeys: ['AGAIN'] });
});

test('what a package keeps in memory is scoped to files that use that package', async () => {
  write(
    'node_modules/keeps/index.js',
    `const fs = require('node:fs'); let age;
     module.exports = () => age ??= fs.readFileSync('age.txt', 'utf8') + process.env.KEPT;`,
  );
  write(
    'node_modules/other-pkg/index.js',
    `module.exports = () => process.env.OTHER_KEPT;`,
  );
  const imports = `import keeps from 'keeps';`;
  const kept = { ...reads('age.txt'), envKeys: ['KEPT'] };
  deepEqual(await inputsOf('keeps();', imports), kept);
  const run = await load(`${imports} export default () => keeps();`);
  startObservingInputs();
  run();
  deepEqual(takeObservedInputs(), nothing);
  startObservingInputs(new Set(['other-pkg']));
  run();
  const ofOther = takeObservedInputs();
  deepEqual(
    [ofOther.envKeys.includes('KEPT'), ofOther.fsReads.includes('age.txt')],
    [false, false],
  );
  startObservingInputs(new Set(['keeps']));
  run();
  const ofKeeps = takeObservedInputs();
  deepEqual(
    [ofKeeps.envKeys.includes('KEPT'), ofKeeps.fsReads.includes('age.txt')],
    [true, true],
  );
  startObservingInputs('all');
  run();
  const { envKeys, fsReads } = takeObservedInputs();
  deepEqual([envKeys.includes('KEPT'), fsReads.includes('age.txt')], [true, true]);
});

test('the fast worker replies with the inputs of each run', async (context) => {
  const { client, evidence, fileNumber } = await startFixture(context, {
    'reads.spec.ts': {
      imports: ['vitest', 'node:fs'],
      baseline: `const { it } = await __vite_ssr_import__('vitest');
        const { existsSync } = await __vite_ssr_import__('node:fs');
        it('reads', () => { existsSync('input.txt'); process.env.TSMUTANT_SAMPLE; });`,
    },
  });
  for (const { observed } of [
    await client.baseline(fileNumber('reads.spec.ts')),
    await evidence('reads.spec.ts', 1),
  ]) {
    const { fsReads, ...others } = observed!;
    equal(fsReads.includes('input.txt'), true);
    deepEqual({ ...others, fsReads: [] }, { ...nothing, envKeys: ['TSMUTANT_SAMPLE'] });
  }
});
