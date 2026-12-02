// Answers the first number wrongly, then ignores the jury's -1 and keeps answering.
use std::io::{BufRead, Write};

fn main() {
    let mut input = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    let mut line = String::new();
    input.read_line(&mut line).unwrap();
    line.clear();
    input.read_line(&mut line).unwrap();
    writeln!(out, "{}", line.trim()).unwrap();
    out.flush().unwrap();
    loop {
        let _ = writeln!(out, "1");
        let _ = out.flush();
    }
}
