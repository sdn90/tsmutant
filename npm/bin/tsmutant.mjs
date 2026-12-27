#!/usr/bin/env node
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import {
  accessSync,
  constants,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
  writeSync,
} from 'node:fs';
import { homedir } from 'node:os';
import path from 'node:path';

const RELEASES = 'https://github.com/sdn90/tsmutant/releases/download';

const TARGETS = {
  'darwin-arm64': 'aarch64-apple-darwin',
  'darwin-x64': 'x86_64-apple-darwin',
  'linux-arm64': 'aarch64-unknown-linux-gnu',
  'linux-x64': 'x86_64-unknown-linux-gnu',
};

function printError(text) {
  writeSync(2, `tsmutant: ${text}\n`);
}

function releaseTarget() {
  const platform = `${process.platform}-${process.arch}`;
  const target = TARGETS[platform];
  if (target === undefined)
    throw new Error(
      `there is no release binary for ${platform}. Build tsmutant from source and set TSMUTANT_BINARY`,
    );
  if (
    process.platform === 'linux' &&
    process.report.getReport().header.glibcVersionRuntime === undefined
  ) {
    throw new Error(
      'the release binary needs glibc. Build tsmutant from source and set TSMUTANT_BINARY',
    );
  }
  return target;
}

function cacheDirectory() {
  const modules = path.resolve('node_modules');
  return existsSync(modules)
    ? path.join(modules, '.cache', 'tsmutant-bin')
    : path.join(homedir(), '.cache', 'tsmutant');
}

async function download(url) {
  const response = await fetch(url);
  if (response.status === 404) return undefined;
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return Buffer.from(await response.arrayBuffer());
}

function verifyChecksum(archive, checksum, url) {
  const expected = checksum.toString('utf8').trim().split(/\s+/)[0];
  const actual = createHash('sha256').update(archive).digest('hex');
  if (actual !== expected)
    throw new Error(`${url}: SHA256 is ${actual}, but the release lists ${expected}`);
}

async function downloadArchive(url) {
  const [archive, checksum] = await Promise.all([download(url), download(`${url}.sha256`)]);
  if (archive === undefined) throw new Error(`${url}: not found`);
  if (checksum === undefined)
    printError(`warning: ${url}.sha256 is not found, so the download is not verified`);
  else verifyChecksum(archive, checksum, url);
  return archive;
}

function installArchive(archive, binary) {
  const directory = path.dirname(binary);
  mkdirSync(directory, { recursive: true });
  const staging = mkdtempSync(path.join(directory, 'download-'));
  try {
    const file = path.join(staging, 'tsmutant.tar.gz');
    writeFileSync(file, archive);
    execFileSync('tar', ['-xzf', file, '-C', staging, 'tsmutant']);
    renameSync(path.join(staging, 'tsmutant'), binary);
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

async function releaseBinary() {
  const { version } = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
  const target = releaseTarget();
  const binary = path.join(cacheDirectory(), `v${version}`, target, 'tsmutant');
  if (!existsSync(binary)) {
    const url = `${RELEASES}/v${version}/tsmutant-${target}.tar.gz`;
    printError(`downloading ${url}`);
    installArchive(await downloadArchive(url), binary);
  }
  return binary;
}

try {
  const binary = process.env.TSMUTANT_BINARY
    ? path.resolve(process.env.TSMUTANT_BINARY)
    : await releaseBinary();
  accessSync(binary, constants.X_OK);
  process.execve(binary, [binary, ...process.argv.slice(2)], process.env);
} catch (error) {
  printError(error.cause ? `${error.message}: ${error.cause.message}` : error.message);
  process.exitCode = 1;
}
