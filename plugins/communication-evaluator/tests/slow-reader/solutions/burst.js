// Reads n with blocking reads, then writes 1..n in large blocking writes,
// before the jury reads any of it.
const fs = require('fs');

function readNumber() {
  const buf = Buffer.alloc(64);
  let text = '';
  while (!text.includes('\n')) {
    const got = fs.readSync(0, buf, 0, buf.length, null);
    if (got === 0) break;
    text += buf.toString('utf8', 0, got);
  }
  return parseInt(text, 10);
}

function main() {
  const n = readNumber();
  const lines = [];
  for (let i = 1; i <= n; i++) lines.push(i);
  const out = Buffer.from(lines.join('\n') + '\n');
  for (let at = 0; at < out.length; ) {
    at += fs.writeSync(1, out, at, Math.min(65536, out.length - at));
  }
}

if (require.main === module) main();
