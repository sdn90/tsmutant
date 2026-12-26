import type { VitestUtils } from 'vitest';

import type { VirtualClock } from './virtual-clock.ts';

export function replaceMethod(
  owner: object,
  name: string,
  replacement: (original: Function, receiver: unknown, values: unknown[]) => unknown,
): void {
  const descriptor = Reflect.getOwnPropertyDescriptor(owner, name);
  const original: unknown = descriptor?.value;
  if (typeof original !== 'function') return;
  const value = new Proxy(original, {
    apply: (_target, receiver, values) => replacement(original, receiver, values),
  });
  Reflect.defineProperty(owner, name, { ...descriptor, value });
}

const isObject = (value: unknown): value is object => typeof value === 'object' && value !== null;

export const prototypeOf = (value: unknown): object => Reflect.getPrototypeOf(Object(value)) ?? {};

function installVirtualUserTiming(clock: VirtualClock): void {
  replaceMethod(Performance.prototype, 'mark', (original, receiver, [name, options]) => {
    const isStartGiven = options != null && (!isObject(options) || Reflect.get(options, 'startTime') != null);
    return Reflect.apply(original, receiver, [
      name,
      isStartGiven ? options : { ...Object(options), startTime: clock.now() },
    ]);
  });
  replaceMethod(Performance.prototype, 'measure', (original, receiver, values) => {
    const [name, from, endMark] = values;
    const { start, end, duration, detail } = (
      isObject(from) ? from : { start: typeof from === 'string' ? from : 0 }
    ) as Partial<Record<'start' | 'end' | 'duration' | 'detail', unknown>>;
    const isEndGiven =
      endMark !== undefined || end !== undefined || (start !== undefined && duration !== undefined);
    return Reflect.apply(
      original,
      receiver,
      isEndGiven ? values : [name, { start: start ?? 0, end: clock.now(), detail }],
    );
  });
  replaceMethod(Performance.prototype, 'timerify', (original, receiver, values) => {
    clock.keepRealTime();
    return Reflect.apply(original, receiver, values);
  });
}

function installVirtualTemporal(clock: VirtualClock): void {
  if (typeof Temporal === 'undefined') return;
  const { Now } = Temporal;
  const { zonedDateTimeISO } = Now;
  const zoned = (timeZone?: unknown): Temporal.ZonedDateTime =>
    zonedDateTimeISO(timeZone as string).add({ milliseconds: clock.skippedMs });
  replaceMethod(Now, 'instant', () => zoned('UTC').toInstant());
  replaceMethod(Now, 'zonedDateTimeISO', (_original, _receiver, [zone]) => zoned(zone));
  replaceMethod(Now, 'plainDateTimeISO', (_original, _receiver, [zone]) => zoned(zone).toPlainDateTime());
  replaceMethod(Now, 'plainDateISO', (_original, _receiver, [zone]) => zoned(zone).toPlainDate());
  replaceMethod(Now, 'plainTimeISO', (_original, _receiver, [zone]) => zoned(zone).toPlainTime());
}

export function installVirtualClockReads(clock: VirtualClock): void {
  const RealDate = Date;
  const realNow = Date.now;
  const virtualNow = (): number => realNow() + clock.skippedMs;
  const readForDate = (): number => {
    clock.noteTimeSensitiveWork();
    return virtualNow();
  };
  const VirtualDate = new Proxy(RealDate, {
    apply: () => new RealDate(readForDate()).toString(),
    construct: (target, values, newTarget) =>
      Reflect.construct(target, values.length === 0 ? [readForDate()] : values, newTarget),
  });
  replaceMethod(RealDate, 'now', virtualNow);
  Object.assign(RealDate.prototype, { constructor: VirtualDate });
  Object.assign(globalThis, { Date: VirtualDate });

  const { bigint } = process.hrtime;
  replaceMethod(Performance.prototype, 'now', (original, receiver) =>
    Reflect.apply(original, receiver, []) + clock.skippedMs,
  );
  replaceMethod(process, 'hrtime', (original, receiver, values) => {
    const [seconds, nanoseconds] = Reflect.apply(original, receiver, values) as [number, number];
    const total = nanoseconds + (clock.skippedMs % 1000) * 1e6;
    const carry = Math.floor(total / 1e9);
    return [seconds + Math.floor(clock.skippedMs / 1000) + carry, total - carry * 1e9];
  });
  process.hrtime.bigint = () => bigint() + BigInt(clock.skippedMs) * 1_000_000n;

  replaceMethod(process, 'uptime', (original) => original() + clock.skippedMs / 1000);
  installVirtualUserTiming(clock);
  installVirtualTemporal(clock);
}

export function noteClockReads(
  clock: Pick<VirtualClock, 'noteTimeSensitiveWork' | 'keepTimeSensitivity'>,
  vi: VitestUtils,
): void {
  const methods: readonly (readonly [object, readonly string[]])[] = [
    [Date, ['now']],
    ...[process.getBuiltinModule('node:perf_hooks').performance, globalThis.performance].map(
      (performance) => [prototypeOf(performance), ['now', 'mark', 'measure', 'timerify']] as const,
    ),
    [process, ['hrtime', 'uptime']],
    [process.hrtime, ['bigint']],
    [
      typeof Temporal === 'undefined' ? {} : Temporal.Now,
      ['instant', 'zonedDateTimeISO', 'plainDateTimeISO', 'plainDateISO', 'plainTimeISO'],
    ],
    [vi, ['getRealSystemTime']],
  ];
  for (const [owner, names] of methods) {
    for (const name of names) {
      replaceMethod(owner, name, (original, receiver, values) => {
        clock.noteTimeSensitiveWork();
        return Reflect.apply(original, receiver, values);
      });
    }
  }
  replaceMethod(vi, 'useFakeTimers', (original, receiver, values) =>
    clock.keepTimeSensitivity(() => Reflect.apply(original, receiver, values)),
  );
}
