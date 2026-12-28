import { deepEqual, equal } from 'node:assert/strict';
import { test } from 'node:test';

import {
  observeLiteral,
  patchCopyBuiltins,
  spreadObserved,
  type ObservationHost,
} from '../observe/carriers.ts';

function makeHost(record: boolean, active = 0): {
  host: ObservationHost;
  deferred: number[];
  observed: number[];
} {
  const deferred: number[] = [];
  const observed: number[] = [];
  return {
    deferred,
    observed,
    host: {
      record,
      active,
      defer(...ids) {
        deferred.push(...ids);
      },
      observe(...ids) {
        observed.push(...ids);
      },
    },
  };
}

test('observeLiteral defers mutants on creation and observes only read fields', () => {
  const { host, deferred, observed } = makeHost(true);
  const settings = observeLiteral(
    { model: 'gpt', confirm: false, theme: 'dark' },
    [
      ['model', 1, () => ''],
      ['confirm', 2, () => true],
      ['theme', 3, () => ''],
    ],
    [],
    host,
  );

  deepEqual(deferred, [1, 2, 3]);
  deepEqual(observed, []);

  equal(settings.model, 'gpt');
  deepEqual(observed, [1]);

  equal(settings.confirm, false);
  deepEqual(observed, [1, 2]);
});

test('spreadObserved preserves carried fields without observing them and drops overwritten keys', () => {
  const { host, observed } = makeHost(true);
  const defaults = observeLiteral(
    { model: 'gpt', confirm: false },
    [
      ['model', 1, () => ''],
      ['confirm', 2, () => true],
    ],
    [],
    host,
  );

  const copied = spreadObserved(host, defaults, { model: 'override' });
  deepEqual(observed, []);

  equal(copied['model'], 'override');
  deepEqual(observed, []);

  equal(copied['confirm'], false);
  deepEqual(observed, [2]);
});

test('structuredClone preserves carried fields across nested objects without observing', () => {
  patchCopyBuiltins();
  const { host, observed } = makeHost(true);
  const nested = observeLiteral({ llm: 'gpt' }, [['llm', 7, () => '']], [], host);
  const defaults = observeLiteral(
    { agent: nested, enabled: true },
    [['enabled', 8, () => false]],
    [],
    host,
  );

  const cloned = structuredClone(defaults);
  deepEqual(observed, []);

  equal((cloned.agent as { llm: string }).llm, 'gpt');
  deepEqual(observed, [7]);
});

test('unknown operations like Object.keys conservatively observe all fields', () => {
  const { host, observed } = makeHost(true);
  const obj = observeLiteral(
    { a: 1, b: 2 },
    [
      ['a', 10, () => 0],
      ['b', 11, () => 0],
    ],
    [],
    host,
  );
  deepEqual(Object.keys(obj), ['a', 'b']);
  deepEqual([...new Set(observed)], [10, 11]);
});

test('active mode returns mutated field or empty object for whole-object mutant', () => {
  const { host: fieldHost } = makeHost(false, 2);
  const obj = observeLiteral(
    { model: 'gpt', confirm: false },
    [
      ['model', 1, () => ''],
      ['confirm', 2, () => true],
    ],
    [99],
    fieldHost,
  );
  equal(obj.model, 'gpt');
  equal(obj.confirm, true);

  const { host: wholeHost } = makeHost(false, 99);
  const empty = observeLiteral(
    { model: 'gpt' },
    [['model', 1, () => '']],
    [99],
    wholeHost,
  );
  deepEqual(empty, {});
});

test('late-activated whole-object mutant hides fields created during record mode', () => {
  const state = { record: true, active: 0 };
  const host: ObservationHost = {
    get record() {
      return state.record;
    },
    get active() {
      return state.active;
    },
    defer() {},
    observe() {},
  };
  const obj = observeLiteral(
    { model: 'gpt', confirm: false },
    [['model', 1, () => '']],
    [99],
    host,
  );
  state.record = false;
  state.active = 99;
  equal(obj.model, undefined);
  equal('model' in obj, false);
  equal('toString' in obj, true);
  equal(typeof obj.toString, 'function');
  deepEqual(Object.keys(obj), []);
  equal(Object.getOwnPropertyDescriptor(obj, 'model'), undefined);
  deepEqual({ ...obj }, {});
});
