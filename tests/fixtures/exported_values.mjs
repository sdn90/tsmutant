import { buildLoader } from './load_build.mjs';

const [directory, entry] = process.argv.slice(2);
const values = {};
for (const build of ['baseline', 'mutant']) {
  values[build] = { ...(await buildLoader(directory, build)(entry)) };
}
console.log(JSON.stringify(values));
