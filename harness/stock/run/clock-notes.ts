import { expect, vi } from 'vitest';

import { noteClockReads, prototypeOf, replaceMethod } from '../../realm/clock-reads.ts';
import { testHost } from './host.ts';

export class ClockNotes {
  #timers = 0;
  #isTimeSensitive = false;

  readonly noteTimeSensitiveWork = (): void => {
    this.#isTimeSensitive = true;
  };

  readonly noteTimer = (): void => {
    this.#timers += 1;
    this.#isTimeSensitive = true;
  };

  keepTimeSensitivity<T>(work: () => T): T {
    const before = this.#isTimeSensitive;
    try {
      return work();
    } finally {
      this.#isTimeSensitive = before;
    }
  }

  take(): { readonly timers: number; readonly isTimeSensitive: boolean } {
    const taken = { timers: this.#timers, isTimeSensitive: this.#isTimeSensitive };
    this.#timers = 0;
    this.#isTimeSensitive = false;
    return taken;
  }
}

const notesKey = Symbol.for('tsmutant.clock-notes');
const pollKey = Symbol.for('tsmutant.poll');
const host = globalThis as { [notesKey]?: ClockNotes };

function noteDates(notes: ClockNotes): void {
  const StockDate = Date;
  const NotedDate = new Proxy(StockDate, {
    apply(target, receiver, values) {
      notes.noteTimeSensitiveWork();
      return Reflect.apply(target, receiver, values);
    },
    construct(target, values, newTarget) {
      if (values.length === 0) notes.noteTimeSensitiveWork();
      return Reflect.construct(target, values, newTarget);
    },
  });
  Object.assign(StockDate.prototype, { constructor: NotedDate });
  Object.assign(globalThis, { Date: NotedDate });
}

function noteTimers(notes: ClockNotes): void {
  const owners: readonly (readonly [object, readonly string[]])[] = [
    [globalThis, ['setTimeout', 'setInterval']],
    [process.getBuiltinModule('node:timers'), ['setTimeout', 'setInterval']],
    [process.getBuiltinModule('node:timers/promises'), ['setTimeout', 'setInterval']],
    [Object(globalThis.AbortSignal), ['timeout']],
    [prototypeOf(Reflect.get(globalThis, 'scheduler')), ['wait']],
    [vi, ['waitFor', 'waitUntil']],
  ];
  for (const [owner, names] of owners) {
    for (const name of names) {
      replaceMethod(owner, name, (original, receiver, values) => {
        notes.noteTimer();
        return Reflect.apply(original, receiver, values);
      });
    }
  }
  testHost.shareChangedBuiltins();
}

function noteChildProcesses(notes: ClockNotes): void {
  const { ChildProcess } = Object(process.getBuiltinModule('node:child_process'));
  replaceMethod(Object(ChildProcess?.prototype), 'spawn', (original, receiver, values) => {
    notes.noteTimeSensitiveWork();
    return Reflect.apply(original, receiver, values);
  });
}

function noteListeningSockets(notes: ClockNotes): void {
  const { Server } = Object(process.getBuiltinModule('node:net'));
  replaceMethod(Object(Server?.prototype), 'listen', (original, receiver, values) => {
    notes.noteTimeSensitiveWork();
    return Reflect.apply(original, receiver, values);
  });
}

function noteAdvancingFakeTimers(notes: ClockNotes): void {
  replaceMethod(vi, 'useFakeTimers', (original, receiver, values) => {
    const result: unknown = Reflect.apply(original, receiver, values);
    if (Reflect.get(Object(values[0]), 'shouldAdvanceTime') === true) notes.noteTimer();
    return result;
  });
}

function notePolls(notes: ClockNotes): void {
  const { poll } = expect;
  if (Reflect.has(poll, pollKey)) return;
  const noted = new Proxy(poll, {
    apply(target, receiver, values) {
      notes.noteTimer();
      return Reflect.apply(target, receiver, values);
    },
    has: (target, key) => key === pollKey || Reflect.has(target, key),
  });
  Object.assign(expect, { poll: noted });
}

export function takeClockNotes(): ClockNotes {
  const known = host[notesKey];
  const notes = known ?? new ClockNotes();
  if (known === undefined) {
    noteClockReads(notes, vi);
    noteDates(notes);
    noteTimers(notes);
    noteChildProcesses(notes);
    noteListeningSockets(notes);
    noteAdvancingFakeTimers(notes);
    host[notesKey] = notes;
  }
  notePolls(notes);
  notes.take();
  return notes;
}
