import { count, json, list, MalformedInput, object, oneOf, positive, text } from './parse.ts';

export type MutantId = number;
export type TestId = string;

export type TestSelection =
  | { readonly kind: 'whole' }
  | { readonly kind: 'tests'; readonly tests: readonly TestId[] };

export interface CountsByTest {
  readonly outsideTests: number;
  readonly tests: Readonly<Record<TestId, number>>;
}

export interface BaselineCommand {
  readonly kind: 'baseline';
  readonly request: number;
  readonly file: number;
}

export interface EvidenceCommand {
  readonly kind: 'evidence';
  readonly request: number;
  readonly file: number;
  readonly mutant: MutantId | null;
  readonly selection: TestSelection;
  readonly knownFailing: readonly TestId[];
  readonly stepBudget: CountsByTest;
  readonly timerBudget: CountsByTest;
  readonly wallClockLimitMs: number;
}

export type Command = BaselineCommand | EvidenceCommand;

export interface Reach {
  readonly reached: readonly MutantId[];
  readonly differing: readonly MutantId[];
  readonly steps: number;
  readonly evaluations: number;
  readonly timers: number;
  readonly isTimeSensitive: boolean;
}

export type FailedPart = 'body' | 'outside-body';

export type BaselineTest =
  | { readonly id: TestId; readonly outcome: 'skipped' }
  | ({ readonly id: TestId; readonly outcome: 'passed'; readonly wallMs: number } & Reach)
  | ({
      readonly id: TestId;
      readonly outcome: 'failed';
      readonly failedIn: FailedPart;
      readonly message: string;
      readonly wallMs: number;
    } & Reach);

export interface CompletedBaseline {
  readonly kind: 'completed';
  readonly tests: readonly BaselineTest[];
  readonly outsideTests: Reach;
  readonly concurrentGroups: readonly (readonly TestId[])[];
  readonly fileErrors: readonly string[];
}

export type BaselineOutcome =
  | CompletedBaseline
  | { readonly kind: 'unsupported'; readonly reason: string };

export type EvidenceOutcome =
  | { readonly kind: 'passed' }
  | { readonly kind: 'failed'; readonly test: TestId | null; readonly message: string }
  | { readonly kind: 'over-budget'; readonly limit: 'steps' | 'timers' | 'wall-clock' | 'no-progress' }
  | { readonly kind: 'missing-tests'; readonly tests: readonly TestId[] }
  | { readonly kind: 'unsupported'; readonly reason: string };

export type ProcessState =
  | { readonly kind: 'clean' }
  | { readonly kind: 'dirty'; readonly reasons: readonly string[] };

export interface ProcessorUse {
  readonly cpuMs: number;
  readonly idleMs: number;
}

export interface BaselineReply extends ProcessorUse {
  readonly kind: 'baseline';
  readonly request: number;
  readonly outcome: BaselineOutcome;
  readonly loadMs: number;
  readonly wallMs: number;
  readonly process: ProcessState;
}

export interface EvidenceReply extends ProcessorUse {
  readonly kind: 'evidence';
  readonly request: number;
  readonly outcome: EvidenceOutcome;
  readonly steps: number;
  readonly timers: number;
  readonly loadMs: number;
  readonly wallMs: number;
  readonly process: ProcessState;
}

export type Reply = { readonly kind: 'ready' } | BaselineReply | EvidenceReply;

function parseSelection(value: unknown, path: string): TestSelection {
  const selection = object(value, path);
  if (oneOf('whole', 'tests')(selection['kind'], `${path}.kind`) === 'whole') {
    return { kind: 'whole' };
  }
  const tests = list(text)(selection['tests'], `${path}.tests`);
  if (tests.length === 0) throw new MalformedInput(`${path}.tests: expected at least one test`);
  return { kind: 'tests', tests };
}

function parseCountsByTest(value: unknown, path: string): CountsByTest {
  const counts = object(value, path);
  const tests = Object.entries(object(counts['tests'], `${path}.tests`));
  return {
    outsideTests: count(counts['outsideTests'], `${path}.outsideTests`),
    tests: Object.fromEntries(
      tests.map(([test, value]) => [test, count(value, `${path}.tests[${test}]`)]),
    ),
  };
}

export function parseCommand(line: string): Command {
  const command = object(json(line, 'command'), 'command');
  const kind = oneOf('baseline', 'evidence')(command['kind'], 'command.kind');
  const target = {
    request: count(command['request'], 'command.request'),
    file: count(command['file'], 'command.file'),
  };
  if (kind === 'baseline') return { kind, ...target };
  return {
    kind,
    ...target,
    mutant: command['mutant'] === null ? null : positive(command['mutant'], 'command.mutant'),
    selection: parseSelection(command['selection'], 'command.selection'),
    knownFailing: list(text)(command['knownFailing'], 'command.knownFailing'),
    stepBudget: parseCountsByTest(command['stepBudget'], 'command.stepBudget'),
    timerBudget: parseCountsByTest(command['timerBudget'], 'command.timerBudget'),
    wallClockLimitMs: positive(command['wallClockLimitMs'], 'command.wallClockLimitMs'),
  };
}

const loneSurrogateEscape = /\\ud[89a-f]/;

const withWellFormedText = (_key: string, value: unknown): unknown =>
  typeof value === 'string' ? value.toWellFormed() : value;

export function encodeReply(reply: Reply): string {
  const line = JSON.stringify(reply);
  return `${loneSurrogateEscape.test(line) ? JSON.stringify(reply, withWellFormedText) : line}\n`;
}
