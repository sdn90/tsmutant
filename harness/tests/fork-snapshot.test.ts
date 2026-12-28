import { deepEqual, equal } from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { PassThrough } from 'node:stream';
import { test } from 'node:test';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

import { createFramedChannel } from '../stock/pool/channel.ts';
import { forkWorkerExecArgv, loadForkAddon } from '../stock/snapshot/fork.ts';

test('forkWithChannel isolates child memory and exchanges framed v8 messages', (t) => {
  if (loadForkAddon() === null) {
    t.skip('fork addon unavailable in this environment');
    return;
  }

  const channelUrl = pathToFileURL(join(import.meta.dirname, '../stock/pool/channel.ts')).href;
  const forkUrl = pathToFileURL(join(import.meta.dirname, '../stock/snapshot/fork.ts')).href;
  const script = `
    import { Socket } from 'node:net';
    import { createFramedChannel } from ${JSON.stringify(channelUrl)};
    import { loadForkAddon } from ${JSON.stringify(forkUrl)};
    const addon = loadForkAddon();
    let shared = 'parent';
    const { pid, fd } = addon.forkWithChannel();
    if (pid === 0) {
      shared = 'child';
      const childChannel = createFramedChannel(new Socket({ fd, readable: true, writable: true }));
      childChannel.onMessage((value) => {
        childChannel.send({ shared, doubled: value.n * 2, err: new Error('boom') });
        void childChannel.flushAndEnd().finally(() => addon.exitNow(0));
      });
      await new Promise(() => {});
    }
    const parentChannel = createFramedChannel(new Socket({ fd, readable: true, writable: true }));
    const received = new Promise((resolve) => parentChannel.onMessage(resolve));
    const closed = new Promise((resolve) => parentChannel.onClose(resolve));
    parentChannel.send({ n: 21 });
    const reply = await received;
    await closed;
    const status = addon.reapChild(pid);
    console.log(JSON.stringify({
      shared,
      replyShared: reply.shared,
      doubled: reply.doubled,
      isError: reply.err instanceof Error,
      message: reply.err?.message,
      status,
    }));
  `;

  const output = execFileSync(
    process.execPath,
    [...forkWorkerExecArgv, '--input-type=module', '-e', script],
    { encoding: 'utf8' },
  );
  deepEqual(JSON.parse(output.trim()), {
    shared: 'parent',
    replyShared: 'child',
    doubled: 42,
    isError: true,
    message: 'boom',
    status: { exited: true, code: 0, signal: 0 },
  });
});

test('FramedChannel reassembles fragmented chunks and coalesced frames', async () => {
  const tx = new PassThrough();
  const rx = new PassThrough();
  const sender = createFramedChannel(tx);
  const receiver = createFramedChannel(rx);

  const chunks: Buffer[] = [];
  tx.on('data', (chunk: Buffer) => chunks.push(chunk));

  sender.send({ kind: 'first', value: 1 });
  sender.send({ kind: 'second', value: new Map([['a', 2]]) });
  await sender.flushAndEnd();

  const wire = Buffer.concat(chunks);
  const got: unknown[] = [];
  receiver.onMessage((msg) => got.push(msg));

  for (let i = 0; i < wire.length; i += 3) {
    rx.write(wire.subarray(i, Math.min(wire.length, i + 3)));
  }

  deepEqual(got, [
    { kind: 'first', value: 1 },
    { kind: 'second', value: new Map([['a', 2]]) },
  ]);
  receiver.destroy();
});

test('FramedChannel.detach suppresses close callbacks', async () => {
  const stream = new PassThrough();
  const channel = createFramedChannel(stream);
  let closed = false;
  channel.onClose(() => {
    closed = true;
  });
  channel.detach();
  await new Promise<void>((resolve) => setImmediate(resolve));
  equal(closed, false);
});
