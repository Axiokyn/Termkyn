//! How many megabytes per second the engine parses:
//! `cargo run --release -p termkyn-vt --example speed`

use std::time::Instant;
use termkyn_vt::Term;

fn main() {
    let plain: String = (0..20_000)
        .map(|i| format!("line {i} with a bit of ordinary text → to fill it up to around here — ok\r\n"))
        .collect();
    let ascii: String =
        (0..20_000).map(|i| format!("line {i} with a bit of plain text to fill it up to around here ok\r\n")).collect();
    let color: String = (0..20_000)
        .map(|i| format!("\x1b[38;2;{};80;90m{i}\x1b[0m \x1b[1;32mok\x1b[m \x1b[4mtext\x1b[24m short\r\n", i % 256))
        .collect();
    let uni = "漢字かな交じり文 naïve 👍 ─│┌ ".repeat(40_000);
    for (name, s) in [("ascii", &ascii), ("text", &plain), ("colors", &color), ("unicode", &uni)] {
        let mut t = Term::new(160, 50, 10_000);
        let start = Instant::now();
        let mut n = 0;
        while start.elapsed().as_millis() < 500 {
            for part in s.as_bytes().chunks(64 << 10) {
                t.feed(part);
                t.events.clear();
            }
            n += s.len();
        }
        println!("{name:8} {:7.0} MB/s", n as f64 / 1e6 / start.elapsed().as_secs_f64());
    }
}
