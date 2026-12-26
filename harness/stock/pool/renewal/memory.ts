import { getHeapStatistics, setFlagsFromString } from 'node:v8';
import { runInNewContext } from 'node:vm';

const growthLimitBytes = 512 * 1024 * 1024;

setFlagsFromString('--expose-gc');
const collectGarbage: () => void = runInNewContext('gc');
setFlagsFromString('--no-expose-gc');

const heapBytes = (): number => getHeapStatistics().used_heap_size;

let heapBytesAfterCollection = heapBytes();

export function limitHeapGrowth(): void {
  if (heapBytes() - heapBytesAfterCollection < growthLimitBytes) return;
  collectGarbage();
  heapBytesAfterCollection = heapBytes();
}
