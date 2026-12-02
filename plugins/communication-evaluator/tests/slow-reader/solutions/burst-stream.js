// Reads n through process.stdin's events, then writes 1..n through
// process.stdout, before the jury reads any of it.
let text = '';
process.stdin.on('data', (chunk) => {
  text += chunk;
  if (!text.includes('\n')) return;
  process.stdin.pause();
  const n = parseInt(text, 10);
  const lines = [];
  for (let i = 1; i <= n; i++) lines.push(i);
  process.stdout.write(lines.join('\n') + '\n');
});
