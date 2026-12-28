import { deepEqual, ok } from 'node:assert/strict';
import { test } from 'node:test';

import { specModule, startFixture, testTimeoutMessage } from './fixture-project.ts';

const passed = { kind: 'passed' } as const;
const clean = { kind: 'clean' } as const;

test('a mutant that changes the realm sets the dirty flag, and the next run is repaired', async (context) => {
  const changes = {
    1: ['delete globalThis.structuredClone;', 'globalThis[structuredClone] changed'],
    2: ['globalThis.queueMicrotask = () => {};', 'globalThis[queueMicrotask] changed'],
    3: ['globalThis.leaked = 1;', 'globalThis[leaked] changed'],
    4: ['Object.prototype.polluted = true;', 'Object.prototype[polluted] changed'],
    5: ['process.env.LEAKED = "1";', 'process.env.LEAKED changed'],
    6: ['globalThis.setTimeout = () => 0;', 'globalThis[setTimeout] changed'],
  } as const;
  const { evidence } = await startFixture(context, {
    'realm.spec.ts': specModule(`
      it('sees the original realm', () => {
        expect(typeof structuredClone).toBe('function');
        expect(String(queueMicrotask)).toContain('function queueMicrotask');
        expect([globalThis.leaked, ({}).polluted, process.env.LEAKED]).toEqual([undefined, undefined, undefined]);
        expect(setTimeout(() => {}, 0)).toBeTypeOf('object');
      });
      ${Object.entries(changes)
        .map(([id, [change]]) => `if (__tsmutant.active === ${id}) it('changes', () => { ${change} });`)
        .join('\n')}`),
  });

  for (const [id, [, reason]] of Object.entries(changes)) {
    const reply = await evidence('realm.spec.ts', Number(id));
    deepEqual(reply.outcome, passed, reason);
    deepEqual(reply.process, { kind: 'dirty', reasons: [reason] });
    const next = await evidence('realm.spec.ts', 10);
    deepEqual([next.outcome, next.process], [passed, clean], reason);
  }
});

test('an open handle sets the dirty flag', async (context) => {
  const { evidence } = await startFixture(context, {
    'server.spec.ts': specModule(`it('listens', async () => {
      const server = process.getBuiltinModule('node:net').createServer();
      await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
    });`),
  });
  const { process } = await evidence('server.spec.ts', 1);
  deepEqual(process, { kind: 'dirty', reasons: ['TCPServerWrap is still open'] });
});

test('timers, spies, stubs and fake timers end with the run that made them', async (context) => {
  const { evidence, trace } = await startFixture(context, {
    'leave.spec.ts': specModule(`it('leaves things behind', () => {
      setTimeout(() => trace('late timeout'), 20);
      setInterval(() => trace('late interval'), 20);
      vi.spyOn(Math, 'random').mockReturnValue(7);
      vi.stubGlobal('stubbed', 1);
      vi.stubEnv('STUBBED', '1');
      vi.useFakeTimers({ now: 0 });
    });`),
    'expect.spec.ts': specModule(`it('sees nothing', async () => {
      expect(vi.isFakeTimers()).toBe(false);
      await new Promise((resolve) => setTimeout(resolve, 60));
      expect(Math.random()).toBeLessThan(1);
      expect(Date.now()).toBeGreaterThan(1e12);
      expect([globalThis.stubbed, process.env.STUBBED]).toEqual([undefined, undefined]);
    });`),
  });

  deepEqual((await evidence('leave.spec.ts', 1)).process, clean);
  deepEqual((await evidence('expect.spec.ts', 1)).outcome, passed);
  deepEqual(trace(), []);
});

test('fake timers do not break the clock of the harness', async (context) => {
  const { client, evidence, fileNumber } = await startFixture(context, {
    'fake.spec.ts': specModule(`
      it('moves one day', () => {
        vi.useFakeTimers();
        const done = vi.fn();
        setTimeout(done, 86_400_000);
        vi.advanceTimersByTime(86_400_000);
        expect(done).toHaveBeenCalledTimes(1);
      });
      it('waits for a microtask while time stands still', async () => { await null; });`),
    'hang.spec.ts': specModule(`it('hangs', () => { vi.useFakeTimers(); return new Promise(() => {}); });`),
  });

  const { outcome } = await client.baseline(fileNumber('fake.spec.ts'));
  ok(outcome.kind === 'completed');
  for (const result of outcome.tests) {
    ok(result.outcome === 'passed', result.id);
    ok(result.wallMs >= 0 && result.wallMs < 1000, `${result.id} took ${result.wallMs} ms`);
  }
  deepEqual((await evidence('hang.spec.ts', 1)).outcome, {
    kind: 'failed',
    test: 'hangs',
    message: testTimeoutMessage(5000),
  });
});

test('symbol and string slots saved and restored to undefined on globalThis stay clean and are deleted', async (context) => {
  const { evidence } = await startFixture(context, {
    'slot-reset.spec.ts': specModule(`
      const symbolSlot = Symbol.for('tsmutant/test-slot');
      const stringSlot = '~effect/Fiber/currentFiber';
      it('checks slots are absent and restores them to undefined', () => {
        expect(symbolSlot in globalThis).toBe(false);
        expect(stringSlot in globalThis).toBe(false);
        const previousSymbol = globalThis[symbolSlot];
        const previousString = globalThis[stringSlot];
        globalThis[symbolSlot] = 1;
        globalThis[stringSlot] = {};
        globalThis[symbolSlot] = previousSymbol;
        globalThis[stringSlot] = previousString;
      });`),
  });

  const first = await evidence('slot-reset.spec.ts', 1);
  deepEqual([first.outcome, first.process], [passed, clean]);
  const second = await evidence('slot-reset.spec.ts', 2);
  deepEqual([second.outcome, second.process], [passed, clean]);
});

test('a leaked value on globalThis or undefined on Object.prototype still sets dirty', async (context) => {
  const { evidence } = await startFixture(context, {
    'slot-leak.spec.ts': specModule(`
      const symbolSlot = Symbol.for('tsmutant/test-slot');
      const stringSlot = '~effect/Fiber/currentFiber';
      if (__tsmutant.active === 1) {
        it('leaks symbol value', () => { globalThis[symbolSlot] = 1; });
      } else if (__tsmutant.active === 2) {
        it('leaks string value', () => { globalThis[stringSlot] = {}; });
      } else if (__tsmutant.active === 3) {
        it('leaks undefined on Object.prototype', () => { Object.prototype.leakedUndefined = undefined; });
      } else {
        it('sees clean realm', () => {
          expect(symbolSlot in globalThis).toBe(false);
          expect(stringSlot in globalThis).toBe(false);
          expect('leakedUndefined' in Object.prototype).toBe(false);
        });
      }`),
  });

  const symLeak = await evidence('slot-leak.spec.ts', 1);
  deepEqual(symLeak.process, { kind: 'dirty', reasons: ['globalThis[Symbol(tsmutant/test-slot)] changed'] });
  const strLeak = await evidence('slot-leak.spec.ts', 2);
  deepEqual(strLeak.process, { kind: 'dirty', reasons: ['globalThis[~effect/Fiber/currentFiber] changed'] });
  const protoLeak = await evidence('slot-leak.spec.ts', 3);
  deepEqual(protoLeak.process, { kind: 'dirty', reasons: ['Object.prototype[leakedUndefined] changed'] });
  const after = await evidence('slot-leak.spec.ts', 4);
  deepEqual([after.outcome, after.process], [passed, clean]);
});
