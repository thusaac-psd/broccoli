// Reads each reply with a blocking read, as an interactive program must.
const fs = require("fs");
const buffer = Buffer.alloc(1 << 16);
let pending = "";
function readLine() {
  for (;;) {
    const newline = pending.indexOf("\n");
    if (newline >= 0) {
      const line = pending.slice(0, newline).trim();
      pending = pending.slice(newline + 1);
      return line;
    }
    const read = fs.readSync(0, buffer, 0, buffer.length, null);
    if (read === 0) process.exit(0);
    pending += buffer.toString("latin1", 0, read);
  }
}
const write = (line) => fs.writeSync(1, line + "\n");

const t = Number(readLine());
for (let game = 0; game < t; game++) {
  const n = Number(readLine());
  let lo = 1;
  let hi = n;
  while (lo < hi) {
    const mid = Math.floor((lo + hi + 1) / 2);
    write(`? ${mid}`);
    const reply = readLine();
    if (reply === "-1") process.exit(0);
    if (reply === ">=") lo = mid;
    else hi = mid - 1;
  }
  write(`! ${lo}`);
  if (readLine() !== "1") process.exit(0);
}
