import { spawn } from 'node:child_process';
import type { ChildProcess } from 'node:child_process';
import { join } from 'node:path';
import type { Duplex } from 'node:stream';
import { pathToFileURL } from 'node:url';

import type {
  PoolOptions,
  PoolRunnerInitializer,
  PoolWorker,
  Vitest,
  WorkerRequest,
} from 'vitest/node';

import { forkWorkerExecArgv } from '../snapshot/fork.ts';
import { createFramedChannel } from './channel.ts';
import type { FramedChannel } from './channel.ts';
import type { HostToTemplate, TemplateToHost } from './fork-worker.ts';

export interface ForkPoolLife {
  readonly cancelGraceMs: number;
  readonly stopGraceMs: number;
}

const defaultLife: ForkPoolLife = {
  cancelGraceMs: 1000,
  stopGraceMs: 500,
};

const workerPath = join(import.meta.dirname, 'fork-worker.ts');

const templateKeyOf = (
  distPath: string,
  execArgv: readonly string[],
  env: Readonly<Record<string, string | undefined>>,
): string =>
  JSON.stringify([
    distPath,
    execArgv,
    env['TZ'],
    env['LC_ALL'],
    env['LANG'],
    env['NODE_OPTIONS'],
    env['NODE_ENV'],
  ]);

interface TemplateProcess {
  readonly key: string;
  readonly proc: ChildProcess;
  readonly control: FramedChannel;
  readonly ready: Promise<void>;
  dead: boolean;
}

type AwaitedResponse = 'nothing' | 'started' | 'testfileFinished' | 'stopped';

interface Seat {
  readonly listeners: Map<string, Set<(value: unknown) => void>>;
  active: boolean;
  awaited: AwaitedResponse;
  exitPromise: Promise<void> | undefined;
  resolveExit: (() => void) | undefined;
  cancelTimer: NodeJS.Timeout | undefined;
  offCancel: (() => void) | undefined;
}

const requestToAwaited: Readonly<Record<string, AwaitedResponse>> = {
  start: 'started',
  run: 'testfileFinished',
  collect: 'testfileFinished',
  stop: 'stopped',
};

export class OwnedForkPool implements PoolRunnerInitializer {
  readonly name = 'owned-forks';
  readonly #vitest: Vitest;
  readonly #life: ForkPoolLife;
  #template: TemplateProcess | undefined;
  #activeSeat: Seat | undefined;
  #pendingSpawn: { readonly resolve: () => void; readonly reject: (error: Error) => void } | undefined;
  #templatesSpawned = 0;
  #runsStarted = 0;
  #closed = false;

  constructor(vitest: Vitest, life: Partial<ForkPoolLife> = {}) {
    this.#vitest = vitest;
    this.#life = { ...defaultLife, ...life };
    vitest.onClose(() => this.close());
  }

  get templatesSpawned(): number {
    return this.#templatesSpawned;
  }

  get runsStarted(): number {
    return this.#runsStarted;
  }

  createPoolWorker(options: PoolOptions): PoolWorker {
    const seat: Seat = {
      listeners: new Map(),
      active: false,
      awaited: 'nothing',
      exitPromise: undefined,
      resolveExit: undefined,
      cancelTimer: undefined,
      offCancel: undefined,
    };

    return {
      name: this.name,
      cacheFs: true,
      canReuse: () => false,
      deserialize: (message) => message,
      start: () => this.#startSeat(seat, options),
      stop: () => this.#stopSeat(seat),
      send: (message: WorkerRequest) => this.#send(seat, message),
      on(event, listener) {
        const set = seat.listeners.get(event);
        if (set === undefined) seat.listeners.set(event, new Set([listener]));
        else set.add(listener);
      },
      off(event, listener) {
        seat.listeners.get(event)?.delete(listener);
      },
    };
  }

  async killCurrent(): Promise<void> {
    const template = this.#template;
    const seat = this.#activeSeat;
    if (template === undefined || template.dead || seat === undefined) return;
    template.control.send({ kind: 'kill' } satisfies HostToTemplate);
    if (seat.exitPromise === undefined) return;
    const exited = await this.#waitWithTimeout(seat.exitPromise, this.#life.stopGraceMs);
    if (!exited) await this.#destroyTemplate(template);
  }

  async close(): Promise<void> {
    this.#closed = true;
    const template = this.#template;
    this.#template = undefined;
    if (template !== undefined) await this.#destroyTemplate(template);
  }

  #send(seat: Seat, message: WorkerRequest): void {
    const isRequest =
      typeof message === 'object' &&
      message !== null &&
      Reflect.get(message, '__vitest_worker_request__') === true;
    const reqType = isRequest ? Reflect.get(message, 'type') : undefined;
    if (!seat.active || this.#template === undefined || this.#template.dead) {
      if (reqType === 'stop') {
        queueMicrotask(() =>
          this.#emit(seat, 'message', { __vitest_worker_response__: true, type: 'stopped' }),
        );
      }
      return;
    }
    if (typeof reqType === 'string' && reqType in requestToAwaited) {
      seat.awaited = requestToAwaited[reqType]!;
    }
    this.#template.control.send({ kind: 'msg', payload: message } satisfies HostToTemplate);
  }

  async #ensureTemplate(
    distPath: string,
    execArgv: readonly string[],
    env: Readonly<Record<string, string | undefined>>,
  ): Promise<TemplateProcess> {
    const key = templateKeyOf(distPath, execArgv, env);
    if (this.#template !== undefined && !this.#template.dead && this.#template.key === key) {
      await this.#template.ready;
      return this.#template;
    }
    if (this.#template !== undefined) {
      const old = this.#template;
      this.#template = undefined;
      await this.#destroyTemplate(old);
    }

    const workerUrl = pathToFileURL(join(distPath, 'worker.js')).href;
    const nodeEnv: NodeJS.ProcessEnv = { ...env };
    const args = [...forkWorkerExecArgv, ...execArgv, workerPath, workerUrl];
    const proc = spawn(process.execPath, args, {
      stdio: ['ignore', 'pipe', 'pipe', 'pipe'],
      env: nodeEnv,
    });
    this.#templatesSpawned += 1;

    const stdout = this.#vitest.logger.outputStream;
    const stderr = this.#vitest.logger.errorStream;
    if (proc.stdout !== null) {
      stdout.setMaxListeners(stdout.getMaxListeners() + 1);
      proc.stdout.pipe(stdout, { end: false });
    }
    if (proc.stderr !== null) {
      stderr.setMaxListeners(stderr.getMaxListeners() + 1);
      proc.stderr.pipe(stderr, { end: false });
    }

    const controlStream = proc.stdio[3] as Duplex;
    const control = createFramedChannel(controlStream);

    let resolveReady: (() => void) | undefined;
    let rejectReady: ((error: Error) => void) | undefined;
    const ready = new Promise<void>((resolve, reject) => {
      resolveReady = resolve;
      rejectReady = reject;
    });

    const template: TemplateProcess = {
      key,
      proc,
      control,
      ready,
      dead: false,
    };
    this.#template = template;

    let bootSettled = false;
    const failBoot = (error: Error): void => {
      if (bootSettled) return;
      bootSettled = true;
      rejectReady?.(error);
    };

    control.onMessage((raw) => {
      const msg = raw as TemplateToHost;
      if (msg.kind === 'ready') {
        if (!bootSettled) {
          bootSettled = true;
          resolveReady?.();
        }
        return;
      }
      if (msg.kind === 'boot-failed') {
        failBoot(new Error(msg.reason));
        void this.#destroyTemplate(template);
        return;
      }
      if (msg.kind === 'spawned') {
        const pending = this.#pendingSpawn;
        this.#pendingSpawn = undefined;
        pending?.resolve();
        return;
      }
      if (msg.kind === 'msg') {
        const seat = this.#activeSeat;
        if (seat !== undefined && seat.active) {
          if (
            typeof msg.payload === 'object' &&
            msg.payload !== null &&
            Reflect.get(msg.payload, '__vitest_worker_response__') === true &&
            Reflect.get(msg.payload, 'type') === seat.awaited
          ) {
            seat.awaited = 'nothing';
          }
          this.#emit(seat, 'message', msg.payload);
        }
        return;
      }
      if (msg.kind === 'exit') {
        this.#finishActiveSeat(msg.code);
      }
    });

    proc.once('error', (error) => {
      failBoot(error);
      this.#markTemplateDead(template, 1);
    });

    proc.once('exit', (code) => {
      failBoot(new Error(`fork template exited with code ${code ?? 'null'}`));
      this.#markTemplateDead(template, code ?? 1);
    });

    await ready;
    return template;
  }

  async #startSeat(seat: Seat, options: PoolOptions): Promise<void> {
    if (this.#closed) throw new Error('fork pool is closed');
    const template = await this.#ensureTemplate(options.distPath, options.execArgv, options.env);
    if (this.#activeSeat !== undefined) {
      const prev = this.#activeSeat;
      if (prev.exitPromise !== undefined) {
        await this.#waitWithTimeout(prev.exitPromise, this.#life.stopGraceMs);
      }
      if (this.#activeSeat !== undefined) {
        await this.killCurrent();
      }
    }
    this.#activeSeat = seat;
    seat.active = true;
    seat.awaited = 'nothing';
    seat.exitPromise = new Promise<void>((resolve) => {
      seat.resolveExit = resolve;
    });
    seat.offCancel = this.#vitest.onCancel(() => {
      seat.cancelTimer ??= setTimeout(() => {
        if (this.#activeSeat === seat && seat.active) void this.killCurrent();
      }, this.#life.cancelGraceMs).unref();
    });

    const spawned = new Promise<void>((resolve, reject) => {
      this.#pendingSpawn = { resolve, reject };
    });
    template.control.send({ kind: 'spawn', env: options.env } satisfies HostToTemplate);
    await spawned;
    this.#runsStarted += 1;
  }

  async #stopSeat(seat: Seat): Promise<void> {
    clearTimeout(seat.cancelTimer);
    seat.offCancel?.();
    seat.offCancel = undefined;
    if (this.#activeSeat === seat && seat.exitPromise !== undefined) {
      const exited = await this.#waitWithTimeout(seat.exitPromise, this.#life.stopGraceMs);
      if (!exited && this.#activeSeat === seat) {
        await this.killCurrent();
      }
    }
    seat.active = false;
    seat.listeners.clear();
  }

  #finishActiveSeat(code: number): void {
    const seat = this.#activeSeat;
    if (seat === undefined) return;
    const awaited = seat.awaited;
    seat.awaited = 'nothing';
    this.#activeSeat = undefined;
    seat.active = false;
    clearTimeout(seat.cancelTimer);
    seat.offCancel?.();
    seat.offCancel = undefined;
    seat.resolveExit?.();
    seat.resolveExit = undefined;
    if (awaited === 'stopped') {
      queueMicrotask(() =>
        this.#emit(seat, 'message', { __vitest_worker_response__: true, type: 'stopped' }),
      );
    } else if (awaited !== 'nothing') {
      queueMicrotask(() =>
        this.#emit(seat, 'message', {
          __vitest_worker_response__: true,
          type: awaited,
          error: new Error('Worker exited'),
        }),
      );
    } else {
      this.#emit(seat, 'exit', code);
    }
  }

  #markTemplateDead(template: TemplateProcess, code: number): void {
    if (template.dead) return;
    template.dead = true;
    template.control.destroy();
    const stdout = this.#vitest.logger.outputStream;
    const stderr = this.#vitest.logger.errorStream;
    if (template.proc.stdout !== null) {
      template.proc.stdout.unpipe(stdout);
      stdout.setMaxListeners(Math.max(1, stdout.getMaxListeners() - 1));
    }
    if (template.proc.stderr !== null) {
      template.proc.stderr.unpipe(stderr);
      stderr.setMaxListeners(Math.max(1, stderr.getMaxListeners() - 1));
    }
    if (this.#template === template) this.#template = undefined;
    const pending = this.#pendingSpawn;
    this.#pendingSpawn = undefined;
    pending?.reject(new Error(`fork template exited with code ${code}`));
    this.#finishActiveSeat(code);
  }

  async #destroyTemplate(template: TemplateProcess): Promise<void> {
    if (template.dead) return;
    const waited = new Promise<void>((resolve) => {
      if (template.proc.exitCode !== null || template.proc.signalCode !== null) resolve();
      else template.proc.once('exit', () => resolve());
    });
    template.control.destroy();
    try {
      template.proc.kill('SIGKILL');
    } catch {}
    await this.#waitWithTimeout(waited, 1000);
    this.#markTemplateDead(template, -1);
  }

  #emit(seat: Seat, event: string, value: unknown): void {
    for (const listener of [...(seat.listeners.get(event) ?? [])]) listener(value);
  }

  #waitWithTimeout(promise: Promise<void>, limitMs: number): Promise<boolean> {
    let timer: NodeJS.Timeout | undefined;
    const timeout = new Promise<false>((resolve) => {
      timer = setTimeout(resolve, limitMs, false);
    });
    return Promise.race([promise.then(() => true), timeout]).finally(() => clearTimeout(timer));
  }
}
