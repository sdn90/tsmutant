import { execFileSync } from 'node:child_process';
import {
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, relative, resolve } from 'node:path';
import type { TestContext } from 'node:test';

import { WorkerClient } from '../dev/worker-client.ts';
import type {
  BaselineReply,
  BatchMutant,
  CompletedBaseline,
  EvidenceBatchReply,
  EvidenceCommand,
  EvidenceReply,
  VisitReply,
  VisitTrial,
} from '../protocol.ts';
import type { RunLimits } from '../stock/instance.ts';
import { StockLane } from '../stock/lane.ts';
import type { TestFileImports } from '../stock/settings/imports.ts';

const binaryPath = process.env['TSMUTANT_BINARY'];
const binary = binaryPath === undefined ? undefined : resolve(binaryPath);
export const skipWithoutBinary = binary === undefined && 'TSMUTANT_BINARY is not set';

const installed = join(import.meta.dirname, '../node_modules');
const settingsResolver = join(import.meta.dirname, '../stock/settings/resolve.ts');
const noLimit = 1_000_000;

interface RecordedMutant {
  readonly id: number;
  readonly module: string;
  readonly replacement: string;
  readonly start: number;
}

export type Files = Readonly<Record<string, string>>;

export function filesBelow(directory: string): Files {
  const entries = readdirSync(directory, { recursive: true, withFileTypes: true });
  const paths = entries.filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name));
  return Object.fromEntries(
    paths.map((path) => [relative(directory, path), readFileSync(path, 'utf8')]),
  );
}

export class StockProject {
  readonly directory = realpathSync(mkdtempSync(join(tmpdir(), 'tsmutant-stock-')));
  readonly root = join(this.directory, 'project');
  readonly #build = join(this.directory, 'build');
  readonly #instrumented = join(this.directory, 'instrumented');
  readonly #settings = join(this.directory, 'settings.json');

  constructor(context: Pick<TestContext, 'after'>, files: Files) {
    context.after(() => rmSync(this.directory, { recursive: true, force: true }));
    mkdirSync(join(this.root, 'node_modules'), { recursive: true });
    for (const name of readdirSync(installed).filter((entry) => !entry.startsWith('.'))) {
      symlinkSync(join(installed, name), join(this.root, 'node_modules', name));
    }
    this.#write('package.json', '{ "type": "module" }');
    for (const [name, text] of Object.entries(files)) this.#write(name, text);
  }

  #write(name: string, text: string): void {
    const path = join(this.root, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, text);
  }

  resolveSettings(only?: readonly string[]): ReadonlyMap<string, TestFileImports> {
    const list = join(this.directory, 'test-files.json');
    if (only) writeFileSync(list, JSON.stringify(only.map((name) => join(this.root, name))));
    const listed = only ? [list] : [];
    execFileSync(process.execPath, [settingsResolver, this.root, this.#settings, ...listed], {
      cwd: this.root,
      stdio: ['ignore', 'ignore', 'pipe'],
    });
    const { testFiles, imports } = JSON.parse(readFileSync(this.#settings, 'utf8')) as {
      readonly testFiles: readonly string[];
      readonly imports: readonly TestFileImports[];
    };
    return new Map(testFiles.map((path, index) => [this.#nameOf(path), imports[index]!]));
  }

  importedBy(testFile: string): readonly string[] | 'unknown' | undefined {
    const imports = this.resolveSettings().get(testFile);
    return imports?.kind === 'modules' ? imports.modules.map((path) => this.#nameOf(path)) : imports?.kind;
  }

  #makeBuilds() {
    this.resolveSettings();
    for (const [command, out] of [
      ['build', this.#build],
      ['instrument', this.#instrumented],
    ] as const) {
      execFileSync(binary!, [command, this.root, `--out=${out}`, `--settings=${this.#settings}`]);
    }
    return JSON.parse(readFileSync(join(this.#build, 'manifest.json'), 'utf8')) as {
      readonly mutants: readonly RecordedMutant[];
      readonly testFiles: readonly {
        readonly id: number;
        readonly module: string;
        readonly spec?: { readonly project: string };
      }[];
    };
  }

  async baselineWithLimits(testFile: string, firstBaselineLimits: RunLimits): Promise<BaselineReply> {
    const { testFiles } = this.#makeBuilds();
    const { id, spec } = testFiles.find(({ module }) => this.#nameOf(module) === testFile)!;
    const lane = new StockLane({
      root: this.root,
      testFiles: new Map(
        testFiles.map((file) => [
          file.id,
          { path: file.module, project: file.spec?.project },
        ]),
      ),
      instrumentedSource: this.#instrumented,
      cacheDirectory: join(this.directory, 'lane'),
      firstBaselineLimits,
    });
    void spec;
    try {
      return await lane.baseline({ kind: 'baseline', request: 1, file: id });
    } finally {
      await lane.close();
      process.exitCode = undefined;
    }
  }

  async startLane(context: Pick<TestContext, 'after'>): Promise<LaneClient> {
    const { mutants, testFiles } = this.#makeBuilds();
    const client = await WorkerClient.startStock(this.#build, this.#instrumented);
    context.after(() => client.stop());
    const map = new Map<string, number>();
    for (const { id, module, spec } of testFiles) {
      const name = this.#nameOf(module);
      if (spec !== undefined) map.set(`${name}\0${spec.project}`, id);
      if (!map.has(name)) map.set(name, id);
    }
    return new LaneClient(
      client,
      map,
      mutants.map((mutant) => ({ ...mutant, module: this.#nameOf(mutant.module) })),
    );
  }

  #nameOf(path: string): string {
    return path.slice(this.root.length + 1);
  }
}

export class LaneClient {
  readonly client: WorkerClient;
  readonly #testFiles: ReadonlyMap<string, number>;
  readonly #mutants: readonly RecordedMutant[];

  constructor(
    client: WorkerClient,
    testFiles: ReadonlyMap<string, number>,
    mutants: readonly RecordedMutant[],
  ) {
    this.client = client;
    this.#testFiles = testFiles;
    this.#mutants = mutants;
  }

  mutant(module: string, replacement: string): number {
    const found = this.#mutants.filter(
      (mutant) => mutant.module === module && mutant.replacement === replacement,
    );
    if (found.length !== 1) {
      const known = this.#mutants.filter((mutant) => mutant.module === module);
      throw new Error(`${module} has ${found.length} mutants ${replacement}: ${JSON.stringify(known)}`);
    }
    return found[0]!.id;
  }

  startOf(mutant: number): number {
    return this.#mutants.find(({ id }) => id === mutant)!.start;
  }

  #file(testFile: string, project?: string): number {
    const key = project === undefined ? testFile : `${testFile}\0${project}`;
    const file = this.#testFiles.get(key);
    if (file === undefined) {
      throw new Error(
        project === undefined ? `No test file ${testFile}` : `No test file ${testFile} in ${project}`,
      );
    }
    return file;
  }

  async measure(testFile: string, project?: string): Promise<CompletedBaseline> {
    const { outcome } = await this.client.baseline(this.#file(testFile, project));
    if (outcome.kind !== 'completed') throw new Error(outcome.reason);
    return outcome;
  }

  baselineReply(testFile: string, project?: string): ReturnType<WorkerClient['baseline']> {
    return this.client.baseline(this.#file(testFile, project));
  }

  evidence(
    testFile: string,
    mutant: number | null,
    limits: Partial<EvidenceCommand> = {},
    project?: string,
  ): Promise<EvidenceReply> {
    return this.client.evidence({
      file: this.#file(testFile, project),
      mutant,
      selection: { kind: 'whole' },
      knownFailing: [],
      stepBudget: { outsideTests: noLimit, tests: {} },
      timerBudget: { outsideTests: noLimit, tests: {} },
      wallClockLimitMs: 30_000,
      ...limits,
    });
  }

  evidenceBatch(
    testFile: string,
    mutants: readonly (Partial<BatchMutant> & { readonly mutant: number })[],
    wallClockLimitMs = 30_000,
    project?: string,
  ): Promise<EvidenceBatchReply> {
    return this.client.evidenceBatch({
      file: this.#file(testFile, project),
      mutants: mutants.map((entry) => ({
        selection: { kind: 'whole' },
        knownFailing: [],
        stepBudget: { outsideTests: noLimit, tests: {} },
        ...entry,
      })),
      wallClockLimitMs,
    });
  }

  visit(
    testFile: string,
    trials: readonly (Partial<VisitTrial> & { readonly mutant: number })[],
    project?: string,
  ): Promise<VisitReply> {
    return this.client.visit({
      file: this.#file(testFile, project),
      knownFailing: [],
      trials: trials.map((entry) => ({
        selection: { kind: 'whole' },
        stepBudget: { outsideTests: noLimit, tests: {} },
        wallClockLimitMs: 30_000,
        ...entry,
      })),
    });
  }
}
