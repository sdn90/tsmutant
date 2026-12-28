import type { EvidenceOutcome, ObservedInputs } from '../../protocol.ts';

export interface TrialForkResult {
  readonly outcome: EvidenceOutcome;
  readonly steps: number;
  readonly observed: ObservedInputs;
}

export type TrialForkWaitResult =
  | { readonly kind: 'result'; readonly result: TrialForkResult; readonly wallMs: number }
  | { readonly kind: 'timeout'; readonly wallMs: number }
  | { readonly kind: 'crashed'; readonly wallMs: number };

export type TrialForkReturn =
  | {
      readonly role: 'child';
      readonly finish: (result: TrialForkResult) => Promise<never>;
      readonly noteOverSteps: () => void;
      readonly unhandledErrors: () => readonly string[];
    }
  | {
      readonly role: 'parent';
      readonly wait: () => Promise<TrialForkWaitResult>;
      readonly kill: () => void;
    };

export interface TrialForkHost {
  readonly forkTrial: (wallClockLimitMs: number) => TrialForkReturn;
}

const hostKey = Symbol.for('tsmutant.trialForkHost');

export function setTrialForkHost(host: TrialForkHost | undefined): void {
  Object.defineProperty(globalThis, hostKey, {
    value: host,
    configurable: true,
    writable: true,
    enumerable: false,
  });
}

export function getTrialForkHost(): TrialForkHost | undefined {
  return Reflect.get(globalThis, hostKey) as TrialForkHost | undefined;
}
