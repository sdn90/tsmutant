import { list, object, oneOf, text } from '../../parse.ts';
import type { JsonObject } from '../../parse.ts';

export interface PoolRequestWithContext {
  readonly message: JsonObject;
  readonly context: JsonObject;
}

export type PoolRequest =
  | ({ readonly kind: 'start'; readonly config: JsonObject } & PoolRequestWithContext)
  | ({ readonly kind: 'run' } & PoolRequestWithContext)
  | { readonly kind: 'stop' }
  | { readonly kind: 'call' };

export type WorkerAnswer =
  | { readonly kind: 'started'; readonly error: unknown }
  | { readonly kind: 'finished' }
  | { readonly kind: 'stopped'; readonly error: unknown }
  | { readonly kind: 'not renewed'; readonly reasons: readonly string[] }
  | { readonly kind: 'call' };

const hasFlag = (message: unknown, name: string): message is JsonObject =>
  typeof message === 'object' && message !== null && Reflect.get(message, name) === true;

export function parsePoolRequest(message: unknown): PoolRequest {
  if (!hasFlag(message, '__vitest_worker_request__')) return { kind: 'call' };
  const type = oneOf('start', 'run', 'collect', 'stop')(message['type'], 'pool request type');
  if (type === 'stop') return { kind: 'stop' };
  const context = object(message['context'], 'pool request context');
  if (type !== 'start') return { kind: 'run', message, context };
  text(context['pool'], 'pool request context.pool');
  return {
    kind: 'start',
    message,
    context,
    config: object(context['config'], 'pool request context.config'),
  };
}

const unrenewed = '__tsmutant_unrenewed_state__';

export const unrenewedState = (reasons: readonly string[]): JsonObject => ({
  [unrenewed]: true,
  reasons,
});

export function parseWorkerAnswer(message: unknown): WorkerAnswer {
  if (hasFlag(message, unrenewed)) {
    return { kind: 'not renewed', reasons: list(text)(message['reasons'], 'renewal reasons') };
  }
  if (!hasFlag(message, '__vitest_worker_response__')) return { kind: 'call' };
  const type = oneOf('started', 'testfileFinished', 'stopped')(message['type'], 'worker answer type');
  return type === 'testfileFinished'
    ? { kind: 'finished' }
    : { kind: type, error: message['error'] };
}

export const workerAnswer = (
  type: 'started' | 'testfileFinished' | 'stopped',
  error?: Error,
): JsonObject => ({
  __vitest_worker_response__: true,
  type,
  ...(error !== undefined && { error }),
});
