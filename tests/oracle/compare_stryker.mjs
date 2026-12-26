import { readFileSync } from 'node:fs';
import { relative } from 'node:path';

const [oraclePath, strykerPath] = process.argv.slice(2);
const readJson = path => JSON.parse(readFileSync(path, 'utf8'));
const [run, ...mutants] = readFileSync(oraclePath, 'utf8').trimEnd().split('\n').map(line => JSON.parse(line));
const oracle = { ...run, mutants };
const stryker = readJson(strykerPath);

const compact = text => text.replaceAll(/[\s;()]/g, '').replaceAll(/["'`]/g, '"');
const DETECTED = new Set(['Killed', 'Timeout']);
const UNDETECTED = new Set(['Survived', 'NoCoverage']);

function strykerPosition(bytes, offset) {
  const before = bytes.subarray(0, offset).toString('utf8').split('\n');
  return `${before.length}:${before.at(-1).length + 1}`;
}

function strykerVerdict({ status }) {
  if (DETECTED.has(status)) return 'detected';
  return UNDETECTED.has(status) ? 'survived' : status;
}

function oracleVerdict(mutant) {
  if (mutant.unparsable !== undefined) return 'unparsable';
  return mutant.runs.some(run => run.result !== 'pass') ? 'detected' : 'survived';
}

function counterpart(mutant, file) {
  const { source, mutants } = stryker.files[file];
  const bytes = readFileSync(mutant.module);
  if (bytes.toString('utf8').trimEnd() !== source.trimEnd()) throw new Error(`${file}: the sources differ`);
  const [start, end] = [mutant.start, mutant.end].map(offset => strykerPosition(bytes, offset));
  const samePlace = mutants.filter(
    ({ mutatorName, location }) =>
      mutatorName === mutant.mutator &&
      `${location.start.line}:${location.start.column}` === start &&
      `${location.end.line}:${location.end.column}` === end
  );
  const sameText = samePlace.filter(({ replacement }) => compact(replacement) === compact(mutant.replacement));
  if (sameText.length === 1) return { match: sameText[0], exact: true };
  const sameArrow = mutants.filter(
    ({ mutatorName, location }) =>
      mutant.mutator === 'ArrowFunction' &&
      mutatorName === 'ArrowFunction' &&
      `${location.end.line}:${location.end.column}` === end
  );
  if (sameArrow.length === 1) return { match: sameArrow[0], exact: true };
  return samePlace.length === 1 ? { match: samePlace[0], exact: false } : { match: undefined };
}

const summary = { compared: 0, agreed: 0, verdicts: {}, otherReplacement: [], unmatched: [], differences: [] };
for (const mutant of oracle.mutants) {
  const file = relative(oracle.root, mutant.module);
  const { match, exact } = counterpart(mutant, file);
  const place = { id: mutant.id, file, mutator: mutant.mutator, start: mutant.start, replacement: mutant.replacement };
  if (match === undefined) {
    summary.unmatched.push(place);
    continue;
  }
  if (!exact) summary.otherReplacement.push({ ...place, stryker: match.replacement });
  const verdicts = [oracleVerdict(mutant), strykerVerdict(match)];
  const key = `oracle ${verdicts[0]}, stryker ${verdicts[1]}`;
  summary.verdicts[key] = (summary.verdicts[key] ?? 0) + 1;
  summary.compared += 1;
  if (verdicts[0] === verdicts[1]) summary.agreed += 1;
  else summary.differences.push({ ...place, verdicts, status: match.status });
}
console.log(JSON.stringify(summary, null, 2));
