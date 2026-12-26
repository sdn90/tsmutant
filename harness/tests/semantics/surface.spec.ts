import { appendFileSync } from 'node:fs';
import {
  afterAll,
  afterEach,
  assert,
  beforeAll,
  beforeEach,
  describe,
  expect,
  expectTypeOf,
  it,
  onTestFailed,
  onTestFinished,
  test,
  vi,
} from 'vitest';

const trace = (event: string) => appendFileSync(process.env['TRACE_FILE']!, `${event}\n`);
const pause = (milliseconds: number) => new Promise((resolve) => setTimeout(resolve, milliseconds));

beforeAll(() => {
  trace('file beforeAll');
  return () => trace('file beforeAll cleanup');
});
afterAll(() => trace('file afterAll 1'));
afterAll(() => trace('file afterAll 2'));

describe('hook order', () => {
  beforeAll(() => trace('beforeAll'));
  afterAll(() => trace('afterAll'));
  beforeEach(() => {
    trace('beforeEach 1');
    return () => trace('beforeEach 1 cleanup');
  });
  beforeEach(async () => {
    await pause(1);
    trace('beforeEach 2');
    return async () => trace('beforeEach 2 cleanup');
  });
  afterEach(() => trace('afterEach 1'));
  afterEach(() => trace('afterEach 2'));

  it('passes', () => {
    onTestFinished(() => trace('finished 1'));
    onTestFinished(() => trace('finished 2'));
    onTestFailed(() => trace('must not run'));
    trace('body');
  });
  it('fails', ({ onTestFinished: finished }) => {
    finished(() => trace('finished'));
    onTestFailed(() => trace('failed 1'));
    onTestFailed(() => trace('failed 2'));
    throw new Error('red');
  });
  describe('nested', () => {
    beforeEach(() => trace('nested beforeEach'));
    afterEach(() => trace('nested afterEach'));
    it('passes', () => trace('nested body'));
  });
});

describe('failing hooks', () => {
  describe('beforeAll', () => {
    beforeAll(() => {
      throw new Error('no start');
    });
    afterAll(() => trace('afterAll after a failed beforeAll'));
    it('does not run', () => trace('must not run'));
  });
  describe('beforeEach', () => {
    beforeEach(() => {
      throw new Error('no start');
    });
    afterEach(() => trace('afterEach after a failed beforeEach'));
    it('fails', () => trace('must not run'));
  });
  describe('afterEach', () => {
    afterEach(() => {
      throw new Error('no end');
    });
    it('fails', () => trace('body before a failed afterEach'));
  });
  describe('onTestFinished', () => {
    it('fails', () => {
      onTestFinished(() => {
        throw new Error('no end');
      });
    });
  });
});

describe('modes', () => {
  it.skip('is skipped', () => trace('must not run'));
  it.todo('is planned');
  it.skipIf(true)('is skipped by condition', () => trace('must not run'));
  it.skipIf(false)('is not skipped by condition', () => {});
  it.runIf(true)('runs by condition', () => {});
  it.runIf(false)('does not run by condition', () => trace('must not run'));
  it('skips itself', ({ skip }) => skip());
  it.fails('is expected to fail', () => expect(1).toBe(2));
  it.fails('is expected to fail but passes', () => {});
  describe.skip('skipped suite', () => {
    beforeAll(() => trace('must not run'));
    it('is skipped', () => trace('must not run'));
  });
  describe.each([1, 2])('suite %i', (value) => {
    test.each([
      [1, 2],
      [3, 4],
    ])(`adds %i and %i to ${value}`, (left, right) => expect(left + right + value).toBeGreaterThan(3));
  });
  it.for([{ name: 'x' }, { name: 'y' }])('names $name', ({ name }, { expect: local }) =>
    local(name).toBe('x'),
  );
});

describe('results of asynchronous work', () => {
  it('rejects', async () => {
    await pause(1);
    throw new Error('late');
  });
  it('is too slow', { timeout: 20 }, () => pause(200));
  it('is slow but in time', { timeout: 500 }, () => pause(20));
  it('blocks for too long', { timeout: 5 }, () => {
    const end = performance.now() + 20;
    while (performance.now() < end);
  });
  it('forgets to wait for an assertion', () => {
    expect(Promise.resolve(1)).resolves.toBe(2);
  });
  it('aborts its signal', { timeout: 20 }, ({ signal }) => {
    signal.addEventListener('abort', () => trace('aborted'));
    return pause(100);
  });
});

describe('expect', () => {
  it('counts assertions', () => {
    expect.assertions(2);
    expect(1).toBe(1);
  });
  it('needs an assertion', () => expect.hasAssertions());
  it('collects soft failures', () => {
    expect.soft(1).toBe(2);
    trace('after a soft failure');
  });
  it('polls until it passes', async () => {
    let count = 0;
    await expect.poll(() => (count += 1), { interval: 1 }).toBe(3);
  });
  it('polls and gives up', async () => {
    await expect.poll(() => 1, { interval: 1, timeout: 10 }).toBe(3);
  });
  it('matches inline snapshots', () => {
    expect({ a: [1] }).toMatchInlineSnapshot(`
      {
        "a": [
          1,
        ],
      }
    `);
    expect(() => {
      throw new Error('red');
    }).toThrowErrorMatchingInlineSnapshot(`[Error: red]`);
  });
  it('rejects a wrong inline snapshot', () => expect(1).toMatchInlineSnapshot(`2`));
  it('extends', () => {
    expect.extend({ toBeOdd: (value: number) => ({ pass: value % 2 === 1, message: () => 'even' }) });
    (expect(3) as unknown as { toBeOdd(): void }).toBeOdd();
    (expect(4) as unknown as { toBeOdd(): void }).toBeOdd();
  });
  it('checks types and asserts', () => {
    expectTypeOf(1).toBeNumber();
    assert.equal(1, 1);
  });
});

describe('vi', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });
  it('mocks functions', () => {
    const double = vi.fn((value: number) => value * 2);
    double(2);
    expect(double).toHaveBeenCalledWith(2);
    expect(double).toHaveReturnedWith(4);
  });
  it('fakes time', async () => {
    vi.useFakeTimers({ now: 0 });
    const tick = vi.fn();
    setInterval(tick, 10);
    await vi.advanceTimersByTimeAsync(35);
    expect(tick).toHaveBeenCalledTimes(3);
    expect(Date.now()).toBe(35);
  });
  it('spies', () => {
    vi.spyOn(Math, 'random').mockReturnValue(0.5);
    expect(Math.random()).toBe(0.5);
  });
  it('forbids a test inside a test', () => {
    it('inner', () => {});
  });
  it('forbids a suite inside a test', () => {
    describe('inner', () => {});
  });
});

describe.concurrent('concurrent', () => {
  let running = 0;
  let highest = 0;
  for (let index = 0; index < 8; index += 1) {
    it(`member ${index}`, async () => {
      running += 1;
      highest = Math.max(highest, running);
      await pause(10);
      running -= 1;
    });
  }
  afterAll(() => trace(`highest concurrency ${highest}`));
});
