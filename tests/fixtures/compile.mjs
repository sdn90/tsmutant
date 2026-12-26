import vm from 'node:vm';

export function compile(mode, code) {
  if (mode === 'module') {
    return async (bindings) => {
      globalThis.fixtureBindings = bindings;
      const source = `const { __tsmutant, log, input } = globalThis.fixtureBindings;\n${code}\n//${Math.random()}`;
      return { ...(await import(`data:text/javascript;base64,${Buffer.from(source).toString('base64')}`)) };
    };
  }
  const head = mode === 'strict' ? 'async function (__tsmutant, log, input) { "use strict";' : 'function (__tsmutant, log, input) {';
  const script = new vm.Script(
    `fixtureResult = (${head}\n${code}\n})(...fixtureBindings)`,
    { importModuleDynamically: vm.constants.USE_MAIN_CONTEXT_DEFAULT_LOADER },
  );
  return (bindings, timeout) => {
    globalThis.fixtureBindings = [bindings.__tsmutant, bindings.log, bindings.input];
    globalThis.fixtureResult = undefined;
    script.runInThisContext({ timeout });
    return globalThis.fixtureResult;
  };
}
