import { Socket } from 'node:net';

import { joinObservedInputs } from '../../observe/inputs.ts';
import { forkWorkerExecArgv, loadForkAddon } from '../snapshot/fork.ts';
import type { ForkAddon } from '../snapshot/fork.ts';
import { setTrialForkHost } from '../snapshot/trial-channel.ts';
import type { TrialForkResult, TrialForkReturn, TrialForkWaitResult } from '../snapshot/trial-channel.ts';
import { createFramedChannel } from './channel.ts';
import type { FramedChannel } from './channel.ts';

type VitestWorkerModule = typeof import('vitest/worker');

export type HostToTemplate =
  | { readonly kind: 'spawn'; readonly env: Readonly<Record<string, string | undefined>> }
  | { readonly kind: 'msg'; readonly payload: unknown }
  | { readonly kind: 'kill' };

export type TemplateToHost =
  | { readonly kind: 'ready' }
  | { readonly kind: 'boot-failed'; readonly reason: string }
  | { readonly kind: 'spawned' }
  | { readonly kind: 'msg'; readonly payload: unknown }
  | { readonly kind: 'exit'; readonly code: number; readonly signal: number };

type TrialToParentFrame =
  | { readonly kind: 'rpc-req'; readonly msg: Record<string, unknown> }
  | { readonly kind: 'over-steps' }
  | { readonly kind: 'trial-result'; readonly result: TrialForkResult };

type ParentToTrialFrame = { readonly kind: 'rpc-res'; readonly msg: Record<string, unknown> };

const readOnlyRpcMethods = new Set([
  'fetch',
  'resolve',
  'transform',
  'resolveSnapshotPath',
  'getSourceMap',
]);

for (const flag of forkWorkerExecArgv) {
  const index = process.execArgv.indexOf(flag);
  if (index >= 0) process.execArgv.splice(index, 1);
}

const errorText = (error: unknown): string => {
  if (typeof error !== 'object' || error === null) return String(error);
  const name = Reflect.get(error, 'name');
  const message = Reflect.get(error, 'message');
  return message === undefined ? String(error) : `${String(name ?? 'Error')}: ${String(message)}`;
};

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

function applyEnv(env: Readonly<Record<string, string | undefined>>): void {
  for (const key of Object.keys(process.env)) {
    if (!(key in env) || env[key] === undefined) delete process.env[key];
  }
  for (const [key, value] of Object.entries(env)) {
    if (value !== undefined) process.env[key] = value;
  }
}

function checkFork(addon: ForkAddon): Promise<string | undefined> {
  const { pid, fd } = addon.forkWithChannel();
  if (pid === 0) {
    const channel = createFramedChannel(new Socket({ fd, readable: true, writable: true }));
    channel.send('ok');
    void channel.flushAndEnd().finally(() => addon.exitNow(0));
    return new Promise<never>(() => {});
  }
  const channel = createFramedChannel(new Socket({ fd, readable: true, writable: true }));
  let sawOk = false;
  channel.onMessage((value) => {
    if (value === 'ok') sawOk = true;
  });
  return new Promise<string | undefined>((resolve) => {
    channel.onClose(() => {
      const status = addon.reapChild(pid);
      if (status.code === 0 && status.signal === 0 && sawOk) resolve(undefined);
      else resolve(`fork probe failed (code=${status.code}, signal=${status.signal}, ok=${sawOk})`);
    });
  });
}

function runChildMain(
  addon: ForkAddon,
  fd: number,
  env: Readonly<Record<string, string | undefined>>,
  vitestWorker: VitestWorkerModule,
): void {
  applyEnv(env);
  const processExit = process.exit.bind(process);
  const parentChannel = createFramedChannel(new Socket({ fd, readable: true, writable: true }));
  const listeners = new Set<(data: unknown) => void>();
  const activeRelays = new Map<string, { readonly replyTo: FramedChannel; readonly origId: string }>();
  let relaySeq = 0;
  let trialChannel: FramedChannel | undefined;
  let trialUnhandled: string[] = [];

  const deliver = (msg: unknown): void => {
    for (const listener of [...listeners]) listener(msg);
  };

  parentChannel.onMessage((msg) => {
    if (isRecord(msg) && msg['t'] === 's' && typeof msg['i'] === 'string') {
      const relay = activeRelays.get(msg['i']);
      if (relay !== undefined) {
        activeRelays.delete(msg['i']);
        relay.replyTo.send({
          kind: 'rpc-res',
          msg: { ...msg, i: relay.origId },
        } satisfies ParentToTrialFrame);
        return;
      }
    }
    deliver(msg);
  });

  parentChannel.onClose(() => {
    if (trialChannel === undefined) processExit(0);
  });

  setTrialForkHost({
    forkTrial(wallClockLimitMs: number): TrialForkReturn {
      const forked = addon.forkWithChannel();
      if (forked.pid === 0) {
        parentChannel.detach();
        activeRelays.clear();
        const channel = createFramedChannel(
          new Socket({ fd: forked.fd, readable: true, writable: true }),
        );
        trialChannel = channel;
        trialUnhandled = [];
        channel.onMessage((frame) => {
          if (isRecord(frame) && frame['kind'] === 'rpc-res' && isRecord(frame['msg'])) {
            deliver(frame['msg']);
          }
        });
        return {
          role: 'child',
          noteOverSteps(): void {
            channel.send({ kind: 'over-steps' } satisfies TrialToParentFrame);
          },
          unhandledErrors(): readonly string[] {
            return trialUnhandled;
          },
          async finish(result: TrialForkResult): Promise<never> {
            channel.send({ kind: 'trial-result', result } satisfies TrialToParentFrame);
            await channel.flushAndEnd();
            addon.exitNow(0);
          },
        };
      }

      const childPid = forked.pid;
      const childSock = createFramedChannel(
        new Socket({ fd: forked.fd, readable: true, writable: true }),
      );
      const started = performance.now();
      let receivedResult: TrialForkResult | undefined;
      let sawOverSteps = false;
      let killed = false;
      let settled = false;
      let resolveWait: ((value: TrialForkWaitResult) => void) | undefined;

      const clearRelays = (): void => {
        for (const [relayId, entry] of [...activeRelays]) {
          if (entry.replyTo === childSock) activeRelays.delete(relayId);
        }
      };

      const settle = (value: TrialForkWaitResult): void => {
        if (settled) return;
        settled = true;
        clearTimeout(timer);
        clearRelays();
        resolveWait?.(value);
      };

      const killChild = (): void => {
        if (killed) return;
        killed = true;
        clearTimeout(timer);
        clearRelays();
        childSock.detach();
        addon.killChild(childPid);
      };

      const timer = setTimeout(() => {
        const wallMs = performance.now() - started;
        killChild();
        if (sawOverSteps) {
          settle({
            kind: 'result',
            result: {
              outcome: { kind: 'over-budget', limit: 'steps' },
              steps: 0,
              observed: joinObservedInputs(),
            },
            wallMs,
          });
        } else {
          settle({ kind: 'timeout', wallMs });
        }
      }, wallClockLimitMs);

      const waitPromise = new Promise<TrialForkWaitResult>((resolve) => {
        resolveWait = resolve;
      });

      childSock.onMessage((raw) => {
        if (!isRecord(raw)) return;
        if (raw['kind'] === 'rpc-req' && isRecord(raw['msg']) && typeof raw['msg']['i'] === 'string') {
          const origId = raw['msg']['i'];
          const relayId = `__tsm_trial_${++relaySeq}`;
          activeRelays.set(relayId, { replyTo: childSock, origId });
          parentChannel.send({ ...raw['msg'], i: relayId });
          return;
        }
        if (raw['kind'] === 'over-steps') {
          sawOverSteps = true;
          return;
        }
        if (raw['kind'] === 'trial-result') {
          receivedResult = raw['result'] as TrialForkResult;
        }
      });

      childSock.onClose(() => {
        const wallMs = performance.now() - started;
        if (!killed) {
          const status = addon.reapChild(childPid);
          if (receivedResult !== undefined && status.code === 0 && status.signal === 0) {
            settle({ kind: 'result', result: receivedResult, wallMs });
            return;
          }
          if (sawOverSteps) {
            settle({
              kind: 'result',
              result: {
                outcome: { kind: 'over-budget', limit: 'steps' },
                steps: 0,
                observed: joinObservedInputs(),
              },
              wallMs,
            });
            return;
          }
        }
        settle({ kind: 'crashed', wallMs });
      });

      return {
        role: 'parent',
        wait: () => waitPromise,
        kill(): void {
          const wallMs = performance.now() - started;
          killChild();
          settle({ kind: 'crashed', wallMs });
        },
      };
    },
  });

  vitestWorker.init({
    post(msg: unknown): void {
      if (trialChannel === undefined) {
        parentChannel.send(msg);
        return;
      }
      if (!isRecord(msg) || msg['t'] !== 'q' || typeof msg['m'] !== 'string') return;
      const method = msg['m'];
      if (method === 'onUnhandledError') {
        const args = msg['a'];
        const first = Array.isArray(args) ? args[0] : undefined;
        trialUnhandled.push(errorText(first));
        return;
      }
      if (readOnlyRpcMethods.has(method) && typeof msg['i'] === 'string') {
        trialChannel.send({ kind: 'rpc-req', msg } satisfies TrialToParentFrame);
        return;
      }
      if (typeof msg['i'] === 'string') {
        const id = msg['i'];
        const reply = { t: 's', i: id, r: method === 'getCountOfFailedTests' ? 0 : undefined };
        queueMicrotask(() => deliver(reply));
      }
    },
    on(cb: (data: unknown) => void): void {
      listeners.add(cb);
    },
    off(cb: (data: unknown) => void): void {
      listeners.delete(cb);
    },
    runTests: (state, traces) => vitestWorker.runBaseTests('run', state, traces),
    collectTests: (state, traces) => vitestWorker.runBaseTests('collect', state, traces),
    setup: vitestWorker.setupEnvironment,
    teardown(): void {
      listeners.clear();
      process.exit = processExit;
      void parentChannel.flushAndEnd().finally(() => addon.exitNow(0));
    },
  });
}

async function main(): Promise<void> {
  const control = createFramedChannel(new Socket({ fd: 3, readable: true, writable: true }));
  const workerUrl = process.argv[2];
  if (workerUrl === undefined) {
    control.send({ kind: 'boot-failed', reason: 'missing vitest worker URL' } satisfies TemplateToHost);
    await control.flushAndEnd();
    process.exit(1);
  }
  const addon = loadForkAddon();
  if (addon === null) {
    control.send({ kind: 'boot-failed', reason: 'fork addon unavailable' } satisfies TemplateToHost);
    await control.flushAndEnd();
    process.exit(1);
  }
  let vitestWorker: VitestWorkerModule;
  try {
    vitestWorker = (await import(workerUrl)) as VitestWorkerModule;
  } catch (error) {
    control.send({ kind: 'boot-failed', reason: errorText(error) } satisfies TemplateToHost);
    await control.flushAndEnd();
    process.exit(1);
  }
  const probeError = await checkFork(addon);
  if (probeError !== undefined) {
    control.send({ kind: 'boot-failed', reason: probeError } satisfies TemplateToHost);
    await control.flushAndEnd();
    process.exit(1);
  }

  let active:
    | { readonly pid: number; readonly channel: FramedChannel; exited: boolean }
    | undefined;

  const killActive = (notify: boolean): void => {
    const current = active;
    if (current === undefined || current.exited) return;
    current.exited = true;
    active = undefined;
    current.channel.detach();
    addon.killChild(current.pid);
    if (notify) control.send({ kind: 'exit', code: -1, signal: 9 } satisfies TemplateToHost);
  };

  control.onMessage((raw) => {
    const msg = raw as HostToTemplate;
    if (msg.kind === 'spawn') {
      killActive(false);
      const { pid, fd } = addon.forkWithChannel();
      if (pid === 0) {
        control.detach();
        runChildMain(addon, fd, msg.env, vitestWorker);
        return;
      }
      const childChannel = createFramedChannel(new Socket({ fd, readable: true, writable: true }));
      const entry = { pid, channel: childChannel, exited: false };
      active = entry;
      childChannel.onMessage((payload) => {
        if (!entry.exited) control.send({ kind: 'msg', payload } satisfies TemplateToHost);
      });
      childChannel.onClose(() => {
        if (entry.exited) return;
        entry.exited = true;
        if (active === entry) active = undefined;
        const status = addon.reapChild(entry.pid);
        control.send({
          kind: 'exit',
          code: status.code,
          signal: status.signal,
        } satisfies TemplateToHost);
      });
      control.send({ kind: 'spawned' } satisfies TemplateToHost);
      return;
    }
    if (msg.kind === 'msg') {
      active?.channel.send(msg.payload);
      return;
    }
    if (msg.kind === 'kill') {
      killActive(true);
    }
  });

  control.onClose(() => {
    killActive(false);
    process.exit(0);
  });

  control.send({ kind: 'ready' } satisfies TemplateToHost);
}

void main();
