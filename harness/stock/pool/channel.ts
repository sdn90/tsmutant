import type { Duplex } from 'node:stream';
import { deserialize, serialize } from 'node:v8';

export interface FramedChannel {
  readonly send: (value: unknown) => void;
  readonly flushAndEnd: () => Promise<void>;
  readonly onMessage: (listener: (value: unknown) => void) => void;
  readonly onClose: (listener: () => void) => void;
  readonly detach: () => void;
  readonly destroy: () => void;
}

const headerBytes = 4;

export function createFramedChannel(socket: Duplex): FramedChannel {
  const messageListeners = new Set<(value: unknown) => void>();
  const closeListeners = new Set<() => void>();
  let buffer: Buffer = Buffer.alloc(0);
  let closed = false;
  let detached = false;

  const emitClose = (): void => {
    if (closed || detached) return;
    closed = true;
    for (const listener of [...closeListeners]) listener();
  };

  const handleData = (chunk: Buffer): void => {
    if (detached || closed) return;
    buffer = buffer.length === 0 ? chunk : Buffer.concat([buffer, chunk]);
    while (buffer.length >= headerBytes) {
      const length = buffer.readUInt32BE(0);
      if (buffer.length < headerBytes + length) return;
      const payload = buffer.subarray(headerBytes, headerBytes + length);
      buffer = buffer.subarray(headerBytes + length);
      const value: unknown = deserialize(payload);
      for (const listener of [...messageListeners]) listener(value);
      if (detached || closed) return;
    }
  };

  const handleError = (): void => {
    emitClose();
  };

  socket.on('data', handleData);
  socket.on('close', emitClose);
  socket.on('error', handleError);

  return {
    send(value: unknown): void {
      if (closed || detached || socket.destroyed || !socket.writable) return;
      const payload = serialize(value);
      const frame = Buffer.allocUnsafe(headerBytes + payload.length);
      frame.writeUInt32BE(payload.length, 0);
      payload.copy(frame, headerBytes);
      socket.write(frame);
    },
    flushAndEnd(): Promise<void> {
      if (closed || detached || socket.destroyed || !socket.writable) return Promise.resolve();
      return new Promise<void>((resolve) => {
        const done = (): void => {
          socket.off('finish', done);
          socket.off('close', done);
          socket.off('error', done);
          resolve();
        };
        socket.once('finish', done);
        socket.once('close', done);
        socket.once('error', done);
        socket.end();
      });
    },
    onMessage(listener: (value: unknown) => void): void {
      messageListeners.add(listener);
    },
    onClose(listener: () => void): void {
      if (closed) listener();
      else closeListeners.add(listener);
    },
    detach(): void {
      if (detached) return;
      detached = true;
      messageListeners.clear();
      closeListeners.clear();
      buffer = Buffer.alloc(0);
      socket.off('data', handleData);
      socket.off('close', emitClose);
      socket.off('error', handleError);
      socket.on('error', () => {});
      socket.destroy();
    },
    destroy(): void {
      emitClose();
      socket.off('data', handleData);
      socket.off('close', emitClose);
      socket.off('error', handleError);
      socket.on('error', () => {});
      socket.destroy();
    },
  };
}
