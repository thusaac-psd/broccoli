use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut out = std::io::stdout().lock();
    let mut line = String::new();
    let mut read = |line: &mut String| -> String {
        line.clear();
        input.read_line(line).unwrap();
        line.trim().to_string()
    };
    let t: u32 = read(&mut line).parse().unwrap();
    for _ in 0..t {
        let n: i64 = read(&mut line).parse().unwrap();
        let (mut lo, mut hi) = (1i64, n);
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            writeln!(out, "? {mid}").unwrap();
            out.flush().unwrap();
            match read(&mut line).as_str() {
                "-1" => return,
                ">=" => lo = mid,
                _ => hi = mid - 1,
            }
        }
        writeln!(out, "! {lo}").unwrap();
        out.flush().unwrap();
        if read(&mut line) != "1" {
            return;
        }
    }
}
