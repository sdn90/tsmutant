import { build, highestMutant } from 'virtual:tsmutant/build';

import { ReachRecorder } from '../../run/reach.ts';
import { baselineSwitch, evidenceSwitch } from '../../run/switch.ts';
import type { MutantSwitch } from '../../run/switch.ts';

const global = globalThis as { __tsmutant?: MutantSwitch };

global.__tsmutant ??=
  build === 'baseline'
    ? baselineSwitch(new ReachRecorder(highestMutant))
    : evidenceSwitch(0, Number.POSITIVE_INFINITY, () => {});
