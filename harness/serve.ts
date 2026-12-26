import { connect } from 'node:net';
import { createInterface } from 'node:readline';

import { encodeReply, parseCommand } from './protocol.ts';
import type {
  BaselineCommand,
  BaselineReply,
  EvidenceBatchCommand,
  EvidenceBatchReply,
  EvidenceCommand,
  EvidenceReply,
  Reply,
} from './protocol.ts';

export interface CommandWorker {
  readonly start: () => Promise<unknown>;
  readonly baseline: (command: BaselineCommand) => Promise<BaselineReply>;
  readonly evidence: (command: EvidenceCommand) => Promise<EvidenceReply>;
  readonly evidenceBatch?: (command: EvidenceBatchCommand) => Promise<EvidenceBatchReply>;
}

export function required(value: string | undefined, name: string): string {
  if (value === undefined) throw new Error(`The worker needs --${name}`);
  return value;
}

export async function serve(
  port: number,
  { start, baseline, evidence, evidenceBatch }: CommandWorker,
  whenClosed: () => void = () => {},
): Promise<void> {
  const socket = connect(port, '127.0.0.1');
  socket.once('close', whenClosed);
  const send = (reply: Reply): boolean => socket.write(encodeReply(reply));
  await start();
  send({ kind: 'ready' });
  for await (const line of createInterface({ input: socket })) {
    const command = parseCommand(line);
    if (command.kind === 'baseline') send(await baseline(command));
    else if (command.kind === 'evidence') send(await evidence(command));
    else if (evidenceBatch !== undefined) send(await evidenceBatch(command));
    else throw new Error('This worker does not support evidence-batch');
  }
}
