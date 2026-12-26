import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

import type {
  PoolOptions,
  PoolRunnerInitializer,
  PoolWorker,
  Vitest,
  WorkerRequest,
} from 'vitest/node';

import type { JsonObject } from '../../parse.ts';
import { forkWorkerExecArgv } from '../snapshot/fork.ts';
import { parsePoolRequest, parseWorkerAnswer, workerAnswer } from './messages.ts';
import type { PoolRequestWithContext } from './messages.ts';
import { workerReuse } from './worker-reuse.ts';

export interface WorkerLife {
  readonly maxRuns: number;
  readonly cancelGraceMs: number;
  readonly renewalLimitMs: number;
}

export const defaultWorkerLife: WorkerLife = {
  maxRuns: 250,
  cancelGraceMs: 1000,
  renewalLimitMs: 10_000,
};

export class IllegalWorkerStep extends Error {
  override name = 'IllegalWorkerStep';
}

export class WorkerLost extends Error {
  override name = 'WorkerLost';
}

interface LiveWorker {
  readonly inner: PoolWorker;
  readonly isRenewed: boolean;
  readonly host: string;
  readonly maxRuns: number;
  runs: number;
  isRetired: boolean;
}

type Awaited = 'nothing' | 'started' | 'testfileFinished' | 'stopped';

interface Seat {
  readonly listeners: Map<string, Set<(value: unknown) => void>>;
  awaited: Awaited;
  config: JsonObject | undefined;
  isCanceled: boolean;
  cancelTimer: NodeJS.Timeout | undefined;
}

export type WorkerState =
  | { readonly kind: 'absent' }
  | { readonly kind: 'starting'; readonly worker: LiveWorker; readonly seat: Seat }
  | { readonly kind: 'ready'; readonly worker: LiveWorker; readonly seat: Seat }
  | { readonly kind: 'running'; readonly worker: LiveWorker; readonly seat: Seat }
  | { readonly kind: 'finished'; readonly worker: LiveWorker; readonly seat: Seat }
  | { readonly kind: 'renewing'; readonly worker: LiveWorker; readonly seat: Seat }
  | { readonly kind: 'idle'; readonly worker: LiveWorker }
  | { readonly kind: 'stopping'; readonly stopped: Promise<void> }
  | { readonly kind: 'failed'; readonly error: Error };

const hostOf = ({ project, environment, env, execArgv }: PoolOptions): string =>
  JSON.stringify([project.name, environment.name, environment.options, env, execArgv]);

const preload = pathToFileURL(join(import.meta.dirname, 'renewal/preload.ts')).href;

const errorOf = (reason: unknown): Error =>
  reason instanceof Error ? reason : new Error(String(reason));

function forward(
  { inner }: LiveWorker,
  request: PoolRequestWithContext,
  changes: JsonObject,
): void {
  const context = { ...request.context, ...changes };
  inner.send({ ...request.message, context } as unknown as WorkerRequest);
}

export class KeptWorker implements PoolRunnerInitializer {
  readonly name: string;
  readonly #vitest: Vitest;
  readonly #pool: PoolRunnerInitializer;
  readonly #life: WorkerLife;
  readonly #newWorkerReasons = new Set<string>();
  #current: WorkerState = { kind: 'absent' };
  #change = Promise.withResolvers<void>();

  constructor(vitest: Vitest, pool: PoolRunnerInitializer, life: Partial<WorkerLife> = {}) {
    this.name = `kept-${pool.name}`;
    this.#vitest = vitest;
    this.#pool = pool;
    this.#life = { ...defaultWorkerLife, ...life };
    vitest.onClose(() => this.kill());
  }

  get state(): WorkerState {
    return this.#current;
  }

  get runsOfWorker(): number {
    return 'worker' in this.#current ? this.#current.worker.runs : 0;
  }

  get newWorkerReasons(): readonly string[] {
    return [...this.#newWorkerReasons];
  }

  get #state(): WorkerState {
    return this.#current;
  }

  set #state(next: WorkerState) {
    this.#current = next;
    this.#change.resolve();
    this.#change = Promise.withResolvers();
  }

  createPoolWorker(options: PoolOptions): PoolWorker {
    const reuse = workerReuse(this.#pool.name, options.environment.name);
    if (reuse.kind === 'new worker for each run') this.#newWorkerReasons.add(reuse.reason);
    const isRenewed = reuse.kind === 'renewed for each run';
    const forkArgs =
      process.platform !== 'win32' && (this.#pool.name === 'forks' || this.#pool.name === 'vmForks')
        ? forkWorkerExecArgv
        : [];
    const execArgv = isRenewed
      ? [...options.execArgv, ...forkArgs, '--expose-internals', '--import', preload]
      : [...options.execArgv, ...forkArgs];
    const inner = this.#pool.createPoolWorker({ ...options, execArgv });
    const worker: LiveWorker = {
      inner,
      isRenewed,
      host: hostOf(options),
      maxRuns: reuse.kind === 'new worker for each run' ? 1 : this.#life.maxRuns,
      runs: 0,
      isRetired: false,
    };
    const seat: Seat = {
      listeners: new Map(),
      awaited: 'nothing',
      config: undefined,
      isCanceled: false,
      cancelTimer: undefined,
    };
    this.#vitest.onCancel(() => this.#cancel(seat));
    return {
      name: this.name,
      ...(inner.cacheFs !== undefined && { cacheFs: inner.cacheFs }),
      ...(inner.reportMemory !== undefined && { reportMemory: inner.reportMemory }),
      canReuse: () => false,
      start: () => this.#take(seat, worker),
      stop: () => this.#leave(seat),
      send: (message) => this.#send(seat, message),
      deserialize: (message) => message,
      on(event, listener) {
        const known = seat.listeners.get(event);
        if (known === undefined) seat.listeners.set(event, new Set([listener]));
        else known.add(listener);
      },
      off: (event, listener) => void seat.listeners.get(event)?.delete(listener),
    };
  }

  retire(): void {
    const state = this.#state;
    if (state.kind === 'idle') void this.#stop(state.worker);
    else if ('worker' in state) state.worker.isRetired = true;
  }

  async kill(): Promise<void> {
    const state = this.#state;
    if (state.kind === 'stopping') return state.stopped;
    if (!('worker' in state)) return;
    const stopped = this.#stop(state.worker);
    if ('seat' in state) this.#lose(state.seat, new WorkerLost('The worker was killed'));
    return stopped;
  }

  async #take(seat: Seat, fresh: LiveWorker): Promise<void> {
    await this.#renewalEnd();
    if (this.#state.kind === 'idle' && this.#state.worker.host !== fresh.host) {
      void this.#stop(this.#state.worker);
    }
    while (this.#state.kind === 'stopping') await this.#state.stopped;
    const state = this.#state;
    switch (state.kind) {
      case 'idle':
        this.#state = {
          kind: state.worker.isRenewed ? 'starting' : 'ready',
          worker: state.worker,
          seat,
        };
        return;
      case 'absent':
        return this.#start(seat, fresh);
      case 'failed':
        throw state.error;
      default:
        throw new IllegalWorkerStep('One kept worker runs one test file at a time');
    }
  }

  async #renewalEnd(): Promise<void> {
    const isRenewing = (): boolean => ['finished', 'renewing'].includes(this.#state.kind);
    if (!isRenewing()) return;
    const limit = setTimeout(() => {
      const state = this.#state;
      if (state.kind !== 'finished' && state.kind !== 'renewing') return;
      if (state.seat.awaited === 'stopped') this.#settle(state.seat, workerAnswer('stopped'));
      void this.#stop(state.worker);
    }, this.#life.renewalLimitMs);
    while (isRenewing()) await this.#change.promise;
    clearTimeout(limit);
  }

  async #start(seat: Seat, worker: LiveWorker): Promise<void> {
    const { inner } = worker;
    this.#state = { kind: 'starting', worker, seat };
    try {
      await inner.start();
    } catch (error) {
      if (this.#has(worker)) this.#state = { kind: 'absent' };
      throw error;
    }
    if (!this.#has(worker)) {
      await inner.stop().catch(() => {});
      throw new WorkerLost('The worker was stopped during its start');
    }
    inner.on('message', (raw) => this.#receive(worker, raw));
    inner.on('error', (error) => this.#crash(worker, errorOf(error), 'alive'));
    inner.on('exit', () => this.#crash(worker, new WorkerLost('The worker exited'), 'gone'));
  }

  #send(seat: Seat, message: WorkerRequest): void {
    const state = this.#state;
    const isOwner = 'seat' in state && state.seat === seat;
    try {
      const request = parsePoolRequest(message);
      switch (request.kind) {
        case 'call':
          if (isOwner) state.worker.inner.send(message);
          return;
        case 'stop':
          seat.awaited = 'stopped';
          if (isOwner && state.kind === 'finished') {
            this.#state = { ...state, kind: 'renewing' };
            state.worker.inner.send(message);
            return;
          }
          if (isOwner && state.kind !== 'ready')
            throw new IllegalWorkerStep(`stop while ${state.kind}`);
          if (isOwner) this.#rest(state.worker, seat);
          this.#settle(seat, workerAnswer('stopped'));
          return;
        case 'start':
          if (seat.config !== undefined) throw new IllegalWorkerStep('A second start');
          seat.awaited = 'started';
          seat.config = { ...request.config, isolate: true };
          if (!isOwner) this.#lose(seat, new WorkerLost('The worker is gone'));
          else if (state.kind === 'ready') this.#settle(seat, workerAnswer('started'));
          else
            forward(state.worker, request, { pool: state.worker.inner.name, config: seat.config });
          return;
        case 'run':
          seat.awaited = 'testfileFinished';
          if (!isOwner) return this.#lose(seat, new WorkerLost('The worker is gone'));
          if (state.kind !== 'ready' || seat.config === undefined) {
            throw new IllegalWorkerStep(`run while ${state.kind}`);
          }
          this.#state = { kind: 'running', worker: state.worker, seat };
          state.worker.runs += 1;
          forward(state.worker, request, { config: seat.config });
          return;
      }
    } catch (error) {
      this.#fail(errorOf(error));
      this.#lose(seat, errorOf(error));
    }
  }

  #receive(worker: LiveWorker, raw: unknown): void {
    const state = this.#state;
    if (!('worker' in state) || !this.#has(worker)) return;
    try {
      const message = worker.inner.deserialize(raw);
      const answer = parseWorkerAnswer(message);
      if (answer.kind === 'call') {
        if (state.kind === 'idle') this.retire();
        else this.#emit(state.seat, 'message', message);
        return;
      }
      if (answer.kind === 'not renewed' && ['renewing', 'idle'].includes(state.kind)) {
        for (const reason of answer.reasons) this.#newWorkerReasons.add(reason);
        return this.retire();
      }
      if (
        answer.kind === 'started' &&
        state.kind === 'starting' &&
        state.seat.awaited === 'started'
      ) {
        if (answer.error === undefined) this.#state = { ...state, kind: 'ready' };
        else void this.#stop(worker);
        return this.#settle(state.seat, message);
      }
      if (answer.kind === 'finished' && state.kind === 'running') {
        if (worker.isRenewed) {
          this.#state = { ...state, kind: 'finished' };
          return this.#settle(state.seat, message);
        }
        this.#rest(worker, state.seat);
        return this.#settle(state.seat, message);
      }
      if (answer.kind === 'stopped' && state.kind === 'renewing') {
        if (answer.error !== undefined) this.retire();
        this.#rest(worker, state.seat);
        return this.#settle(state.seat, message);
      }
      throw new IllegalWorkerStep(`${answer.kind} while ${state.kind}`);
    } catch (error) {
      this.#fail(errorOf(error));
    }
  }

  #crash(worker: LiveWorker, error: Error, process: 'alive' | 'gone'): void {
    const state = this.#state;
    if (!this.#has(worker)) return;
    if (process === 'alive') void this.#stop(worker);
    else this.#state = { kind: 'absent' };
    if ('seat' in state) this.#lose(state.seat, error);
  }

  #has(worker: LiveWorker): boolean {
    return 'worker' in this.#state && this.#state.worker === worker;
  }

  #rest(worker: LiveWorker, seat: Seat): void {
    if (worker.isRetired || seat.isCanceled || worker.runs >= worker.maxRuns)
      void this.#stop(worker);
    else this.#state = { kind: 'idle', worker };
  }

  #stop({ inner }: LiveWorker): Promise<void> {
    const stopped = inner.stop().then(
      () => leaveStopping({ kind: 'absent' }),
      (error: unknown) => leaveStopping({ kind: 'failed', error: errorOf(error) }),
    );
    const leaveStopping = (next: WorkerState): void => {
      if (this.#state.kind === 'stopping' && this.#state.stopped === stopped) this.#state = next;
    };
    this.#state = { kind: 'stopping', stopped };
    return stopped;
  }

  #fail(error: Error): void {
    const state = this.#state;
    this.#state = { kind: 'failed', error };
    if ('worker' in state) void state.worker.inner.stop().catch(() => {});
    if ('seat' in state) this.#lose(state.seat, error);
  }

  async #leave(seat: Seat): Promise<void> {
    clearTimeout(seat.cancelTimer);
    const state = this.#state;
    if (!('seat' in state) || state.seat !== seat) return;
    if (state.kind === 'ready') this.#rest(state.worker, seat);
    else await this.#stop(state.worker);
  }

  #cancel(seat: Seat): void {
    seat.isCanceled = true;
    seat.cancelTimer ??= setTimeout(() => {
      if ('seat' in this.#state && this.#state.seat === seat) void this.kill();
    }, this.#life.cancelGraceMs).unref();
  }

  #lose(seat: Seat, error: Error): void {
    if (seat.awaited !== 'nothing') this.#settle(seat, workerAnswer(seat.awaited, error));
  }

  #settle(seat: Seat, message: unknown): void {
    seat.awaited = 'nothing';
    clearTimeout(seat.cancelTimer);
    this.#answer(seat, message);
  }

  #answer(seat: Seat, message: unknown): void {
    queueMicrotask(() => this.#emit(seat, 'message', message));
  }

  #emit(seat: Seat, event: string, value: unknown): void {
    for (const listener of [...(seat.listeners.get(event) ?? [])]) listener(value);
  }
}
