import { evidenceSwitch } from '../run/switch.ts';

const mutant = Number(process.env['TSMUTANT_ACTIVE']);
if (mutant > 0) {
  Object.assign(globalThis, {
    __tsmutant: evidenceSwitch(mutant, Number.POSITIVE_INFINITY, () => {}),
  });
}
