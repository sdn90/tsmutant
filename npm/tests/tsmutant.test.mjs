import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  chmodSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  readdirSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const wrapper = fileURLToPath(new URL('../bin/tsmutant.mjs', import.meta.url));
const releaseServer = new URL('./release-server.mjs', import.meta.url).href;
const targets = [
  'aarch64-apple-darwin',
  'x86_64-apple-darwin',
  'x86_64-unknown-linux-gnu',
  'aarch64-unknown-linux-gnu',
];

function writeProgram(file, text) {
  writeFileSync(file, `#!/bin/sh\n${text}\n`);
  chmodSync(file, 0o755);
}

function workspace(t) {
  const root = realpathSync(mkdtempSync(path.join(tmpdir(), 'tsmutant-npm-')));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const directories = {
    home: path.join(root, 'home'),
    project: path.join(root, 'project'),
    release: path.join(root, 'release'),
  };
  for (const directory of Object.values(directories)) mkdirSync(directory);
  return directories;
}

function publishRelease({ release }, program) {
  writeProgram(path.join(release, 'tsmutant'), program);
  for (const target of targets) {
    const archive = path.join(release, `tsmutant-${target}.tar.gz`);
    execFileSync('tar', ['-czf', archive, '-C', release, 'tsmutant']);
    const digest = createHash('sha256').update(readFileSync(archive)).digest('hex');
    writeFileSync(`${archive}.sha256`, `${digest}  ${path.basename(archive)}\n`);
  }
}

function run({ home, project, release }, args, environment = {}) {
  const { TSMUTANT_BINARY, ...inherited } = process.env;
  return spawnSync(process.execPath, ['--import', releaseServer, wrapper, ...args], {
    cwd: project,
    encoding: 'utf8',
    env: { ...inherited, HOME: home, RELEASE_FILES: release, ...environment },
  });
}

function installedFiles(directory) {
  return existsSync(directory)
    ? readdirSync(directory, { recursive: true }).filter(
        (file) => path.basename(file) === 'tsmutant',
      )
    : [];
}

test('the binary gets the arguments unchanged and its exit code comes back', (t) => {
  const files = workspace(t);
  const binary = path.join(files.home, 'local build');
  writeProgram(binary, 'printf "<%s>" "$@"; exit 7');
  const result = run(files, ['run', '--mutate', 'src/**', 'two words', ''], {
    TSMUTANT_BINARY: binary,
  });
  assert.equal(result.stdout, '<run><--mutate><src/**><two words><>');
  assert.equal(result.stderr, '');
  assert.equal(result.status, 7);
});

test('a signal that ends the binary ends the command', (t) => {
  const files = workspace(t);
  const binary = path.join(files.home, 'stops');
  writeProgram(binary, 'kill -TERM $$');
  assert.equal(run(files, [], { TSMUTANT_BINARY: binary }).signal, 'SIGTERM');
});

test('a TSMUTANT_BINARY that does not exist is an error and not a download', (t) => {
  const files = workspace(t);
  publishRelease(files, 'echo released');
  const result = run(files, [], { TSMUTANT_BINARY: path.join(files.home, 'absent') });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /absent/);
  assert.equal(result.stdout, '');
});

test('a second run in a project uses the binary in node_modules without a download', (t) => {
  const files = workspace(t);
  mkdirSync(path.join(files.project, 'node_modules'));
  publishRelease(files, 'echo released');
  assert.equal(run(files, []).stdout, 'released\n');
  rmSync(files.release, { recursive: true });
  const second = run(files, []);
  assert.equal(second.stdout, 'released\n');
  assert.equal(second.stderr, '');
  assert.equal(
    installedFiles(path.join(files.project, 'node_modules/.cache/tsmutant-bin')).length,
    1,
  );
  assert.equal(installedFiles(files.home).length, 0);
});

test('a directory without node_modules uses the cache in the home directory', (t) => {
  const files = workspace(t);
  publishRelease(files, 'echo released');
  assert.equal(run(files, []).stdout, 'released\n');
  assert.equal(installedFiles(path.join(files.home, '.cache/tsmutant')).length, 1);
  assert.deepEqual(readdirSync(files.project), []);
});

test('an archive with a different checksum is not installed or run', (t) => {
  const files = workspace(t);
  publishRelease(files, 'echo released');
  for (const target of targets) {
    writeFileSync(
      path.join(files.release, `tsmutant-${target}.tar.gz.sha256`),
      `${'0'.repeat(64)}  tsmutant\n`,
    );
  }
  const result = run(files, []);
  assert.equal(result.status, 1);
  assert.match(result.stderr, /SHA256/);
  assert.equal(result.stdout, '');
  assert.equal(installedFiles(files.home).length, 0);
});

test('a release without a checksum runs with a warning', (t) => {
  const files = workspace(t);
  publishRelease(files, 'echo released');
  for (const target of targets)
    rmSync(path.join(files.release, `tsmutant-${target}.tar.gz.sha256`));
  const result = run(files, []);
  assert.equal(result.stdout, 'released\n');
  assert.match(result.stderr, /not verified/);
});

test('a checksum that the server fails to send stops the install', (t) => {
  const files = workspace(t);
  publishRelease(files, 'echo released');
  for (const target of targets)
    rmSync(path.join(files.release, `tsmutant-${target}.tar.gz.sha256`));
  const result = run(files, [], { MISSING_FILE_STATUS: '503' });
  assert.equal(result.status, 1);
  assert.match(result.stderr, /HTTP 503/);
  assert.equal(installedFiles(files.home).length, 0);
});
