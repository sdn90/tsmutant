import { compileBody, readManifest } from './load_build.mjs';
import { mutantSwitch } from './switch_contract.mjs';

const [directory, id] = process.argv.slice(2);
const record = readManifest(directory).modules.find((module) => module.id === id);
const steps = {};
for (const build of ['baseline', 'mutant']) {
  const switchObject = mutantSwitch();
  const noExports = async () => ({});
  await compileBody(directory, record[build])(noExports, noExports, {}, () => {}, {}, switchObject);
  steps[build] = switchObject.steps;
}
console.log(JSON.stringify(steps));
