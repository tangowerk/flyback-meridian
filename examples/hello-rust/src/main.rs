//! A program for Flyback's shell, and for every other computer. Change whatever you like: it belongs to you (MIT-0).
//!
//!     hello            says hello
//!     hello Kim Jo     to everybody by name
//!     ls | hello -     numbers the lines that come through the pipe

use std::io::{self, BufRead, Write};

fn main() -> io::Result<()> {
    let names: Vec<String> = std::env::args().skip(1).collect();
    let mut out = io::stdout().lock();
    if names.first().is_some_and(|n| n == "-") {
        for (n, line) in io::stdin().lock().lines().enumerate() {
            writeln!(out, "{:4}  {}", n + 1, line?)?;
        }
        return Ok(());
    }
    if names.is_empty() {
        writeln!(out, "Hello, world!")?;
    }
    for name in names {
        writeln!(out, "Hello, {name}!")?;
    }
    Ok(())
}
