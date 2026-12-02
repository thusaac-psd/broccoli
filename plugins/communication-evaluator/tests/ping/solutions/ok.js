// Answers each number as its line arrives.
let k = null;
let buffered = "";
process.stdin.on("data", (chunk) => {
  buffered += chunk;
  let newline;
  while ((newline = buffered.indexOf("\n")) >= 0) {
    const value = Number(buffered.slice(0, newline));
    buffered = buffered.slice(newline + 1);
    if (k === null) {
      k = value;
    } else {
      if (value < 0) process.exit(0);
      process.stdout.write(`${value + 1}\n`);
      if (--k === 0) process.exit(0);
    }
  }
});
