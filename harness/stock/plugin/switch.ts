import { evidenceSwitch } from '../../run/switch.ts';
import type { MutantSwitch } from '../../run/switch.ts';

const global = globalThis as { __tsmutant?: MutantSwitch };

global.__tsmutant ??= evidenceSwitch(0, Number.POSITIVE_INFINITY, () => {});
