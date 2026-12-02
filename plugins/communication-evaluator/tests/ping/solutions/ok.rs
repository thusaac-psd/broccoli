use std::io::{BufRead, Write};

fn main() {
    let mut input = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    let mut line = String::new();
    input.read_line(&mut line).unwrap();
    let k: u64 = line.trim().parse().unwrap();
    for _ in 0..k {
        line.clear();
        input.read_line(&mut line).unwrap();
        let x: i64 = line.trim().parse().unwrap();
        if x < 0 {
            return;
        }
        writeln!(out, "{}", x + 1).unwrap();
        out.flush().unwrap();
    }
}
