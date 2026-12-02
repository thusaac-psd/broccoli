// Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value.
use std::io::{BufRead, Write};

fn main() {
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).unwrap();
    let n: usize = line.trim().parse().unwrap();
    let mut answer = String::from("!");
    for i in 1..=n {
        answer.push_str(&format!(" {}", i % n + 1));
    }
    answer.push('\n');
    let mut out = std::io::stdout().lock();
    out.write_all(answer.as_bytes()).unwrap();
    out.flush().unwrap();
}
