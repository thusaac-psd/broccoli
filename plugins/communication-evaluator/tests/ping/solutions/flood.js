// Writes answers as fast as it can without ever reading.
const fs = require("fs");
const block = "1\n".repeat(4096);
for (;;) fs.writeSync(1, block);
