// Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value.
const fs = require("fs");
let buffered = "";
process.stdin.on("data", (chunk) => {
  buffered += chunk;
  const newline = buffered.indexOf("\n");
  if (newline < 0) return;
  const n = Number(buffered.slice(0, newline));
  const parts = ["!"];
  for (let i = 1; i <= n; i++) parts.push(String((i % n) + 1));
  fs.writeSync(1, parts.join(" ") + "\n");
  process.exit(0);
});
