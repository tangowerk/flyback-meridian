//! Whether this Flyback can load an app: `check FILE`. For packages that are made by hand, see scripts/showcase-check.py.

use flyback_package::{App, Head};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args().nth(1).ok_or("usage: check FILE")?;
    let file = std::fs::read(&path)?;
    let head = Head::read(&file)?;
    if file.len() as u64 != head.whole() {
        return Err(format!("{} bytes, {} are said to be in it", file.len(), head.whole()).into());
    }
    App::read(&file[..head.size])?;
    println!("{} {}, {} KB of data", head.name, head.version, head.own >> 10);
    Ok(())
}
