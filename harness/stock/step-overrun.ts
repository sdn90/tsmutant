import { randomUUID } from 'node:crypto';

export class StepOverrun {
  readonly signal = `tsmutant step overrun ${randomUUID()}`;
  #end = '';
  #isSeen = false;

  get isSeen(): boolean {
    return this.#isSeen;
  }

  read(output: string): void {
    if (this.#isSeen) return;
    const text = this.#end + output;
    this.#isSeen = text.includes(this.signal);
    this.#end = text.slice(1 - this.signal.length);
  }
}

export function onErrorOutput(listen: (output: string) => void): void {
  const { stderr } = process;
  stderr.write = new Proxy(stderr.write, {
    apply(write, receiver, values: Parameters<typeof stderr.write>) {
      listen(String(values[0]));
      return Reflect.apply(write, receiver, values);
    },
  });
}
