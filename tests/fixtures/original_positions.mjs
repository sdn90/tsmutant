import { readFileSync } from 'node:fs';
import { SourceMap } from 'node:module';

const [file, ...tokens] = process.argv.slice(2);
const body = readFileSync(file, 'utf8');
const url = body.match(/\n\/\/# sourceMappingURL=data:[^,]+;base64,(\S+)\n$/)[1];
const map = new SourceMap(JSON.parse(Buffer.from(url, 'base64').toString()));
const positions = tokens.map((token) => {
  const lines = body.split('\n').slice(0, -3);
  const line = lines.findIndex((text) => text.includes(token));
  const { originalSource, originalLine, originalColumn } = map.findEntry(line, lines[line].indexOf(token));
  return { originalSource, originalLine, originalColumn };
});
console.log(JSON.stringify(positions));
