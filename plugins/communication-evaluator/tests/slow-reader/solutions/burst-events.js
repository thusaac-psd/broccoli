// Reads n through process.stdin's events, then writes 1..n in large blocking
// writes, before the jury reads any of it.
const fs = require('fs');

let text = '';
process.stdin.on('data', (chunk) => {
  text += chunk;
  if (!text.includes('\n')) return;
  process.stdin.pause();
  const n = parseInt(text, 10);
  const lines = [];
  for (let i = 1; i <= n; i++) lines.push(i);
  const out = Buffer.from(lines.join('\n') + '\n');
  for (let at = 0; at < out.length; ) {
    at += fs.writeSync(1, out, at, Math.min(65536, out.length - at));
  }
});
