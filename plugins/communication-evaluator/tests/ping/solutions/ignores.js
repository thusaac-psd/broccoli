// Answers the first number wrongly, then ignores the jury's -1 and keeps answering.
const fs = require("fs");
let buffered = "";
let lines = 0;
process.stdin.on("data", (chunk) => {
  buffered += chunk;
  if (lines === 0 && buffered.split("\n").length > 2) {
    lines = 2;
    process.stdin.pause();
    fs.writeSync(1, buffered.split("\n")[1] + "\n");
    for (;;) fs.writeSync(1, "1\n");
  }
});
