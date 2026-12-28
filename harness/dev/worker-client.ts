import { spawn } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'node:net';
import type { AddressInfo, Socket } from 'node:net';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

import type {
  BaselineReply,
  EvidenceBatchCommand,
  EvidenceBatchReply,
  EvidenceCommand,
  EvidenceReply,
  Reply,
  VisitCommand,
  VisitReply,
} from '../protocol.ts';

const harness = join(import.meta.dirname, '..');

export interface WorkerExit {
  readonly code: number | null;
  readonly errorOutput: string;
}

export class WorkerClient {
  readonly #child: ChildProcess;
  readonly #socket: Socket;
  readonly #replies: AsyncIterator<string>;
  readonly exited: Promise<WorkerExit>;
  #request = 0;

  private constructor(child: ChildProcess, socket: Socket, exited: Promise<WorkerExit>) {
    this.#child = child;
    this.#socket = socket;
    this.#replies = createInterface({ input: socket })[Symbol.asyncIterator]();
    this.exited = exited;
  }

  static start(build: string, settings: string): Promise<WorkerClient> {
    return WorkerClient.#start('worker.ts', [`--build=${build}`, `--settings=${settings}`]);
  }

  static startStock(build: string, instrumentedSource: string): Promise<WorkerClient> {
    return WorkerClient.#start('stock/worker.ts', [
      `--build=${build}`,
      `--instrumented-source=${instrumentedSource}`,
    ]);
  }

  static async #start(program: string, options: readonly string[]): Promise<WorkerClient> {
    const server = createServer().listen(0, '127.0.0.1');
    await once(server, 'listening');
    const { port } = server.address() as AddressInfo;
    const child = spawn(
      process.execPath,
      [join(harness, program), `--port=${port}`, ...options],
      { stdio: ['ignore', 'ignore', 'pipe'], detached: true },
    );
    let errorOutput = '';
    child.stderr.on('data', (chunk: Buffer) => {
      errorOutput += chunk.toString();
    });
    const exited = once(child, 'close').then(([code]) => ({ code, errorOutput }));
    const [socket] = (await Promise.race([
      once(server, 'connection'),
      exited.then((exit) => Promise.reject(new Error(exit.errorOutput))),
    ])) as [Socket];
    server.close();
    socket.on('error', () => {});
    const client = new WorkerClient(child, socket, exited);
    const ready = await client.#receive();
    if (ready.kind !== 'ready') throw new Error('The worker did not start with "ready"');
    return client;
  }

  async baseline(file: number): Promise<BaselineReply> {
    this.sendLine(JSON.stringify({ kind: 'baseline', request: ++this.#request, file }));
    return (await this.#receive()) as BaselineReply;
  }

  async evidence(command: Omit<EvidenceCommand, 'kind' | 'request'>): Promise<EvidenceReply> {
    this.sendLine(JSON.stringify({ kind: 'evidence', request: ++this.#request, ...command }));
    return (await this.#receive()) as EvidenceReply;
  }

  async evidenceBatch(
    command: Omit<EvidenceBatchCommand, 'kind' | 'request'>,
  ): Promise<EvidenceBatchReply> {
    this.sendLine(JSON.stringify({ kind: 'evidence-batch', request: ++this.#request, ...command }));
    return (await this.#receive()) as EvidenceBatchReply;
  }

  async visit(command: Omit<VisitCommand, 'kind' | 'request'>): Promise<VisitReply> {
    this.sendLine(JSON.stringify({ kind: 'visit', request: ++this.#request, ...command }));
    return (await this.#receive()) as VisitReply;
  }

  sendLine(line: string): void {
    this.#socket.write(`${line}\n`);
  }

  stop(): Promise<WorkerExit> {
    try {
      process.kill(-this.#child.pid!, 'SIGKILL');
    } catch {
      this.#child.kill('SIGKILL');
    }
    return this.exited;
  }

  async #receive(): Promise<Reply> {
    const { value, done } = await this.#replies.next();
    if (done) throw new Error(`The worker stopped: ${(await this.exited).errorOutput}`);
    return JSON.parse(value) as Reply;
  }
}
