import { join } from 'node:path';

import type { Plugin } from 'vite';
import type {} from 'vitest/config';
import type { VitestPluginContext } from 'vitest/node';

import type { InstrumentedSource } from './instrumented-source.ts';

export const switchModule = join(import.meta.dirname, 'switch.ts');
const runModule = join(import.meta.dirname, '../run/setup.ts');

const buildModule = 'virtual:tsmutant/build';
const resolvedBuildModule = `\0${buildModule}`;
const harnessDirectory = join(import.meta.dirname, '../..');

export class SourceTextDiffers extends Error {
  override name = 'SourceTextDiffers';

  constructor(module: string) {
    super(
      `${module}: the text in Vite is not the text that tsmutant instrumented. ` +
        'A plugin of the project changed it, or the file changed after `tsmutant instrument`.',
    );
  }
}

const moduleStart = 'globalThis.__tsmutant.moduleStarted?.();';
const moduleEnd = 'globalThis.__tsmutant.moduleEnded?.();';
const textBeforeFirstStatement =
  /^(?:#!.*|\s+|\/\/.*|\/\*[\s\S]*?\*\/|(['"])use [^'"\n]*\1;?)*/;

type DefineCacheKey = VitestPluginContext['experimental_defineCacheKeyGenerator'];
type PluginContext = VitestPluginContext & { readonly defineCacheKeyGenerator?: DefineCacheKey };

type MappedCode = Pick<ReturnType<InstrumentedSource['read']>, 'code' | 'map'>;

const withModuleStart = ({ code, map }: MappedCode): MappedCode => {
  const before = textBeforeFirstStatement.exec(code)?.[0] ?? '';
  const linesBefore = before.split('\n');
  const indent = ' '.repeat(linesBefore.at(-1)!.length);
  const mappedLines = map.mappings.split(';');
  mappedLines.splice(linesBefore.length - 1, 0, '', '');
  return {
    code: `${before}\n${moduleStart}\n${indent}${code.slice(before.length)}`,
    map: { ...map, mappings: mappedLines.join(';') },
  };
};

const withoutSourceMapComment = (source: string): string =>
  source.replace(/\/[/*][#@][ \t]+sourceMappingURL=.*$/gm, '').trimEnd();

const isSameSource = (left: string, right: string): boolean =>
  left === right || withoutSourceMapComment(left) === withoutSourceMapComment(right);

export const instrumentation = (source: InstrumentedSource): Plugin => ({
  name: 'tsmutant:instrumentation',
  enforce: 'pre',
  config: {
    order: 'post',
    handler(config) {
      const test = (config.test ??= {});
      test.setupFiles = [runModule, switchModule, ...[test.setupFiles ?? []].flat()];
      test.sequence = { ...test.sequence, setupFiles: 'list' };
    },
  },
  configResolved({ server }) {
    server.fs.allow.push(harnessDirectory);
  },
  configureVitest(context: PluginContext) {
    const defineCacheKey =
      context.defineCacheKeyGenerator ?? context.experimental_defineCacheKeyGenerator;
    defineCacheKey(({ id }) => {
      const module = source.moduleWithCodeOf(id);
      return module?.kind === 'instrumented' ? source.code(module.files) : undefined;
    });
  },
  resolveId: (id) => (id === buildModule ? resolvedBuildModule : undefined),
  load: (id) =>
    id === resolvedBuildModule
      ? `export const build = ${JSON.stringify(source.build)};\n` +
        `export const highestMutant = ${source.highestMutant};\n`
      : undefined,
  transform: {
    order: 'pre',
    handler(textInVite, id) {
      const module = source.moduleWithCodeOf(id);
      if (module?.kind !== 'instrumented') return undefined;
      const { code, map, original } = source.read(module);
      if (!isSameSource(textInVite, original)) throw new SourceTextDiffers(module.id);
      const importOfSwitch = `import ${JSON.stringify(switchModule)};`;
      if (source.build === 'mutant') return { code: `${code}\n${importOfSwitch}\n`, map };
      const started = withModuleStart({ code, map });
      return { ...started, code: `${started.code}\n${importOfSwitch}${moduleEnd}\n` };
    },
  },
});
