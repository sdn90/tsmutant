import {
  isHarnessTurnPending,
  now,
  runMicrotasksAndTicks,
  startImmediate,
  startTimer,
  stopImmediate,
  stopTimer,
} from './clock.ts';
import type { PendingWork } from './pending-work.ts';

const pendingWorkCheckMs = 1;

export interface VirtualTimer {
  readonly dueMs: number;
  readonly delayMs: number;
  readonly action: () => void;
  readonly isReferenced: () => boolean;
}

export class VirtualClock {
  readonly #pendingWork: PendingWork;
  readonly #timers: VirtualTimer[] = [];
  #skippedMs = 0;
  #canSkip = true;
  #isTimeSensitive = false;
  #whenStuck = (): void => {};
  #stopNextCheck = (): void => {};

  constructor(pendingWork: PendingWork) {
    this.#pendingWork = pendingWork;
  }

  get skippedMs(): number {
    return this.#skippedMs;
  }

  get hasTimers(): boolean {
    return this.#timers.length > 0;
  }

  readonly now = (): number => now() + this.#skippedMs;

  get referencedTimers(): number {
    return this.#timers.filter(({ isReferenced }) => isReferenced()).length;
  }

  startTimer(
    action: () => void,
    delayMs: number,
    startedMs = this.now(),
    isReferenced = (): boolean => false,
  ): VirtualTimer {
    const timer = { dueMs: startedMs + delayMs, delayMs, action, isReferenced };
    const before = this.#timers.findLastIndex(({ dueMs }) => dueMs <= timer.dueMs);
    this.#timers.splice(before + 1, 0, timer);
    return timer;
  }

  stopTimer(timer: VirtualTimer): void {
    const index = this.#timers.indexOf(timer);
    if (index >= 0) this.#timers.splice(index, 1);
  }

  startRun(whenStuck: () => void): void {
    this.endRun();
    this.#skippedMs = 0;
    this.#canSkip = true;
    this.#isTimeSensitive = false;
    this.#whenStuck = whenStuck;
    this.#checkNextTurn();
  }

  endRun(): void {
    this.#stopNextCheck();
    this.#timers.length = 0;
  }

  readonly keepRealTime = (): void => {
    this.#canSkip = false;
  };

  readonly noteTimeSensitiveWork = (): void => {
    this.#isTimeSensitive = true;
  };

  takeTimeSensitivity(): boolean {
    const isTimeSensitive = this.#isTimeSensitive;
    this.#isTimeSensitive = false;
    return isTimeSensitive;
  }

  keepTimeSensitivity<Value>(work: () => Value): Value {
    const before = this.#isTimeSensitive;
    try {
      return work();
    } finally {
      this.#isTimeSensitive = before;
    }
  }

  readonly #check = (): void => {
    const [next] = this.#timers;
    const isDue = next !== undefined && next.dueMs <= this.now();
    if (!isDue && this.#pendingWork.canContinue()) {
      if (next !== undefined && !isHarnessTurnPending()) this.noteTimeSensitiveWork();
      return this.#checkLater();
    }
    if (next === undefined) {
      this.#checkLater();
      return this.#whenStuck();
    }
    if (!isDue && !this.#canSkip) return this.#checkLater();

    if (!isDue) this.#skippedMs += Math.ceil(next.dueMs - this.now());
    this.#fireDueTimers();
  };

  #fireDueTimers(): void {
    const nowMs = this.now();
    let isRunOver = false;
    this.#stopNextCheck = () => {
      isRunOver = true;
    };
    try {
      let timer = this.#nextDueTimer(nowMs);
      while (timer !== undefined && !isRunOver) {
        this.stopTimer(timer);
        timer.action();
        runMicrotasksAndTicks();
        timer = this.#nextDueTimer(nowMs, timer.delayMs);
      }
    } finally {
      if (!isRunOver) this.#checkNextTurn();
    }
  }

  #nextDueTimer(nowMs: number, previousDelayMs?: number): VirtualTimer | undefined {
    const due = this.#timers.filter(({ dueMs }) => dueMs <= nowMs);
    return due.find(({ delayMs }) => delayMs === previousDelayMs) ?? due[0];
  }

  #checkNextTurn(): void {
    const immediate = startImmediate(this.#check);
    this.#stopNextCheck = () => stopImmediate(immediate);
  }

  #checkLater(): void {
    const timer = startTimer(this.#check, pendingWorkCheckMs);
    this.#stopNextCheck = () => stopTimer(timer);
  }
}
