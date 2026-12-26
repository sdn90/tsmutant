import { compileBody, readManifest } from './load_build.mjs';

const [directory] = process.argv.slice(2);
const files = new Set(readManifest(directory).modules.flatMap((module) => [module.baseline, module.mutant]));
const failures = [];
for (const file of files) {
  try {
    compileBody(directory, file);
  } catch (error) {
    failures.push(`${file}: ${error}`);
  }
}
console.log(JSON.stringify({ compiled: files.size, failures }));
