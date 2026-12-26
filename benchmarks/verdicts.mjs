import { readFileSync } from 'node:fs';
const [a, b] = process.argv.slice(2).map((p) => JSON.parse(readFileSync(p, 'utf8')));
const cls = (s) => (['Killed', 'Timeout', 'RuntimeError'].includes(s) ? 'Detected' : s);
const table = (r) => {
  const m = new Map();
  for (const [f, v] of Object.entries(r.files))
    for (const x of v.mutants) {
      const l = x.location;
      const key = [f.replace(/^.*?src\//, 'src/'), l.start.line, l.start.column, l.end.line, l.end.column, x.mutatorName, String(x.replacement).replace(/[\s;()"']/g, '')].join('|');
      m.set(key, m.has(key) ? 'DUP' : cls(x.status));
    }
  return m;
};
const [ta, tb] = [table(a), table(b)];
const pairs = {};
const differ = {};
let matched = 0;
for (const [k, s] of ta) {
  if (!tb.has(k)) continue;
  matched++;
  const p = `${s} / ${tb.get(k)}`;
  pairs[p] = (pairs[p] ?? 0) + 1;
  if (s !== tb.get(k)) {
    const f = `${p} ${k.split('|')[0]}`;
    differ[f] = (differ[f] ?? 0) + 1;
  }
}
console.log({ a: ta.size, b: tb.size, matched }, pairs);
console.log(Object.entries(differ).sort((x, y) => y[1] - x[1]).slice(0, 40).map(([k, n]) => `${n}\t${k}`).join('\n'));
