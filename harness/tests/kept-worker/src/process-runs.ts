import os from 'node:os';

const process = os as { runsOfProcess?: number };
process.runsOfProcess = (process.runsOfProcess ?? 0) + 1;

export const { runsOfProcess } = process;
