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

export interface BatchMutant {
  readonly mutant: MutantId;
  readonly selection: TestSelection;
  readonly knownFailing: readonly TestId[];
  readonly stepBudget: CountsByTest;
}

export interface EvidenceBatchCommand {
  readonly kind: 'evidence-batch';
  readonly request: number;
  readonly file: number;
  readonly mutants: readonly BatchMutant[];
  readonly wallClockLimitMs: number;
}

export interface VisitTrial {
  readonly mutant: MutantId;
  readonly startBefore?: TestId | undefined;
  readonly selection: TestSelection;
  readonly stepBudget: CountsByTest;
  readonly wallClockLimitMs: number;
}

export interface VisitCommand {
  readonly kind: 'visit';
  readonly request: number;
  readonly file: number;
  readonly knownFailing: readonly TestId[];
  readonly trials: readonly VisitTrial[];
}

export type Command = BaselineCommand | EvidenceCommand | EvidenceBatchCommand | VisitCommand;

export interface Reach {
  readonly reached: readonly MutantId[];
  readonly differing: readonly MutantId[];
  readonly deferred?: readonly MutantId[];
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

export interface ObservedInputs {
  readonly envKeys: readonly string[];
  readonly envAll: boolean;
  readonly fsReads: readonly string[];
  readonly loadedNativeAddon: boolean;
  readonly externalEffect: string | null;
}

export interface BaselineReply extends ProcessorUse {
  readonly kind: 'baseline';
  readonly request: number;
  readonly outcome: BaselineOutcome;
  readonly loadMs: number;
  readonly wallMs: number;
  readonly process: ProcessState;
  readonly observed?: ObservedInputs | undefined;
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
  readonly observed?: ObservedInputs | undefined;
}

export interface BatchMutantResult {
  readonly mutant: MutantId;
  readonly outcome: EvidenceOutcome | null;
  readonly steps: number;
}

export interface EvidenceBatchReply extends ProcessorUse {
  readonly kind: 'evidence-batch';
  readonly request: number;
  readonly results: readonly BatchMutantResult[];
  readonly loadMs: number;
  readonly wallMs: number;
  readonly process: ProcessState;
  readonly observed?: ObservedInputs | undefined;
}

export type VisitTrialOutcome =
  | EvidenceOutcome
  | {
      readonly kind: 'needs-separate-load';
      readonly reason: 'no-fork' | 'active-handle' | 'crashed' | 'null-branch-failed';
    };

export interface VisitTrialReply {
  readonly mutant: MutantId;
  readonly outcome: VisitTrialOutcome;
  readonly steps: number;
  readonly wallMs: number;
}

export interface VisitReply extends ProcessorUse {
  readonly kind: 'visit';
  readonly request: number;
  readonly trials: readonly VisitTrialReply[];
  readonly loadMs: number;
  readonly wallMs: number;
  readonly process: ProcessState;
  readonly observed?: ObservedInputs | undefined;
}

export type Reply =
  | { readonly kind: 'ready' }
  | BaselineReply
  | EvidenceReply
  | EvidenceBatchReply
  | VisitReply;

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

function parseBatchMutant(value: unknown, path: string): BatchMutant {
  const item = object(value, path);
  return {
    mutant: positive(item['mutant'], `${path}.mutant`),
    selection: parseSelection(item['selection'], `${path}.selection`),
    knownFailing: list(text)(item['knownFailing'], `${path}.knownFailing`),
    stepBudget: parseCountsByTest(item['stepBudget'], `${path}.stepBudget`),
  };
}

function parseVisitTrial(value: unknown, path: string): VisitTrial {
  const trial = object(value, path);
  const startBefore =
    trial['startBefore'] === undefined ? undefined : text(trial['startBefore'], `${path}.startBefore`);
  return {
    mutant: positive(trial['mutant'], `${path}.mutant`),
    ...(startBefore !== undefined && { startBefore }),
    selection: parseSelection(trial['selection'], `${path}.selection`),
    stepBudget: parseCountsByTest(trial['stepBudget'], `${path}.stepBudget`),
    wallClockLimitMs: positive(trial['wallClockLimitMs'], `${path}.wallClockLimitMs`),
  };
}

export function parseCommand(line: string): Command {
  const command = object(json(line, 'command'), 'command');
  const kind = oneOf('baseline', 'evidence', 'evidence-batch', 'visit')(
    command['kind'],
    'command.kind',
  );
  const target = {
    request: count(command['request'], 'command.request'),
    file: count(command['file'], 'command.file'),
  };
  if (kind === 'baseline') return { kind, ...target };
  if (kind === 'evidence-batch') {
    const mutants = list(parseBatchMutant)(command['mutants'], 'command.mutants');
    if (mutants.length === 0) throw new MalformedInput('command.mutants: expected at least one mutant');
    return {
      kind,
      ...target,
      mutants,
      wallClockLimitMs: positive(command['wallClockLimitMs'], 'command.wallClockLimitMs'),
    };
  }
  if (kind === 'visit') {
    return {
      kind,
      ...target,
      knownFailing: list(text)(command['knownFailing'], 'command.knownFailing'),
      trials: list(parseVisitTrial)(command['trials'], 'command.trials'),
    };
  }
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
