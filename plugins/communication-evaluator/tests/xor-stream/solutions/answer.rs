use std::io::{BufRead, Write};

fn main() {
    let mut input = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    let mut line = String::new();
    input.read_line(&mut line).unwrap();
    let q: u64 = line.trim().parse().unwrap();
    for _ in 0..q {
        line.clear();
        if input.read_line(&mut line).unwrap() == 0 {
            return;
        }
        let mut parts = line
            .split_ascii_whitespace()
            .map(|x| x.parse::<u64>().unwrap());
        let (a, b) = (parts.next().unwrap(), parts.next().unwrap());
        writeln!(out, "{}", a ^ b).unwrap();
        out.flush().unwrap();
    }
}
