// Writes answers as fast as it can without ever reading.
use std::io::Write;

fn main() {
    let mut out = std::io::stdout().lock();
    let block = "1\n".repeat(4096);
    loop {
        if out.write_all(block.as_bytes()).is_err() {
            std::process::exit(1);
        }
    }
}
