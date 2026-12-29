//! A recording in a file: a line that says what it is, then the events as they came.

use crate::Result;
use luneo_beam_record::{Event, take};
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub const HEAD: &[u8] = b"luneo-beam recording 1\n";

/// Calls `each` with every event. A last one that isn't whole is left out: the connection may have broken there.
pub fn read(path: &Path, mut each: impl FnMut(&Event) -> Result<()>) -> Result<()> {
    let name = path.display();
    let mut file = File::open(path).map_err(|e| format!("{name}: {e}"))?;
    let mut head = [0; HEAD.len()];
    if file.read_exact(&mut head).is_err() || head != HEAD {
        return Err(format!("{name} is no recording of this version"));
    }
    let (mut data, mut from) = (Vec::new(), 0);
    loop {
        while let Some((event, n)) = take(&data[from..]).map_err(|_| format!("{name} is damaged"))? {
            each(&event)?;
            from += n;
        }
        data.drain(..std::mem::take(&mut from));
        let len = data.len();
        data.resize(len + (1 << 20), 0);
        let n = file.read(&mut data[len..]).map_err(|e| format!("{name}: {e}"))?;
        data.truncate(len + n);
        if n == 0 {
            return Ok(());
        }
    }
}
