import { connect } from 'node:net';
import { createInterface } from 'node:readline';

import { encodeReply, parseCommand } from './protocol.ts';
import type {
  BaselineCommand,
  BaselineReply,
  EvidenceCommand,
  EvidenceReply,
  Reply,
} from './protocol.ts';

export interface CommandWorker {
  readonly start: () => Promise<unknown>;
  readonly baseline: (command: BaselineCommand) => Promise<BaselineReply>;
  readonly evidence: (command: EvidenceCommand) => Promise<EvidenceReply>;
}

export function required(value: string | undefined, name: string): string {
  if (value === undefined) throw new Error(`The worker needs --${name}`);
  return value;
}

export async function serve(
  port: number,
  { start, baseline, evidence }: CommandWorker,
  whenClosed: () => void = () => {},
): Promise<void> {
  const socket = connect(port, '127.0.0.1');
  socket.once('close', whenClosed);
  const send = (reply: Reply): boolean => socket.write(encodeReply(reply));
  await start();
  send({ kind: 'ready' });
  for await (const line of createInterface({ input: socket })) {
    const command = parseCommand(line);
    send(await (command.kind === 'baseline' ? baseline(command) : evidence(command)));
  }
}
