#!/bin/zsh
set -u
round=$1
workers=${2:-8}
tool=${3:-both}
root=${0:A:h:h}
out=$root/benchmarks/out
mkdir -p $out
tsmutant=$root/target/release/tsmutant
export NODE_OPTIONS=--no-experimental-webstorage

folders=(src/components/shared src/stores src/services)
tsmutant_globs=()
stryker_globs=()
for folder in $folders; do
  tsmutant_globs+=(--mutate "$folder/**")
  stryker_globs+=("$folder/**/*.ts" "$folder/**/*.tsx")
done
stryker_globs+=('!src/**/*.test.ts' '!src/**/*.test.tsx' '!src/**/*.spec.ts' '!src/**/*.spec.tsx')

echo "round $round, $workers workers, $(date '+%F %T')"

if [[ $tool != stryker ]]; then
echo "tsmutant load before: $(uptime | sd '.*load averages: ' '')"
cd $root/corpus/openhands
/usr/bin/time -p $tsmutant run . $tsmutant_globs --jobs $workers --no-cache \
  --report $out/openhands-bench-tsmutant-$round.json 2>&1 | tail -25
echo "tsmutant load after: $(uptime | sd '.*load averages: ' '')"

fi

if [[ $tool != tsmutant ]]; then
echo "stryker load before: $(uptime | sd '.*load averages: ' '')"
cd $root/corpus/openhands-stryker
for attempt in 1 2 3 4 5 6; do
  echo "stryker attempt $attempt, $(date '+%T')"
  REPORT=$out/openhands-bench-stryker-$round.json TIMING_OUT=$out/openhands-bench-stryker-$round.jsonl \
    /usr/bin/time -p npx stryker run stryker.baseline.config.mjs \
    --mutate "${(j:,:)stryker_globs}" --concurrency $workers > $out/openhands-bench-stryker-$round.attempt$attempt.log 2>&1
  rg 'Instrumented|Initial test run|static mutants|Done in|ERROR|^real|^user|^sys' $out/openhands-bench-stryker-$round.attempt$attempt.log | cut -c1-220
  rg -q 'failed tests in the initial test run' $out/openhands-bench-stryker-$round.attempt$attempt.log || break
done
echo "stryker load after: $(uptime | sd '.*load averages: ' '')"
fi
