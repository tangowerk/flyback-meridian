//! A large file in the place of another one, for whoever has the time to wait: a new kernel.

use crate::{Answer, Device, Error, Files};
use alloc::vec;
use core::task::Poll;
use luneo_beam_home::{Fault, Zone};

/// A few of the longest commands of a card, and as many blocks of the table as belong to them.
const PIECE: usize = 64 << 10;

/// Writes `data` to `aside`, reads it again with a card that was started anew, and only what is right gets the name `to`. What was there before
/// goes first: there may be no room for both. So whenever the power goes, `to` is whole or isn't there, and no other file has changed.
///
/// `card` starts the card, `alive` is called again and again. False: the card gives back something else than was written.
pub fn exchange<D: Device + 'static>(
    mut card: impl FnMut() -> Result<D, D::Error>, mut alive: impl FnMut(), (seconds, zone): (u64, Zone), aside: &str, to: &str, data: &[u8],
) -> Result<bool, Error<D::Error>> {
    let mut fresh = || {
        let files = Files::new(card().map_err(Error::Card)?);
        files.set_time(seconds, zone);
        *files.core.mine.borrow_mut() = Some(to.trim_start_matches('/').into());
        Ok::<_, Error<D::Error>>(files)
    };
    let mut files = fresh()?;
    for old in [aside, to] {
        match wait(|| files.remove(old)) {
            Err(Error::Fault(Fault::NotFound)) => {}
            done => done?,
        }
        alive();
    }
    let mut at = 0;
    for piece in data.chunks(PIECE) {
        wait(|| files.write(aside, at, piece))?;
        at += piece.len() as u64;
        alive();
    }
    wait(|| files.settle())?;
    // How much is free now: the next ones don't know what this one has done.
    wait(|| files.tidy())?;
    alive();

    // One that remembers nothing.
    let mut files = fresh()?;
    let new = wait(|| files.find(aside))?;
    if new.entry.size != data.len() as u64 {
        return Ok(false);
    }
    let (mut got, mut buffer) = (0, vec![0; PIECE]);
    while got < data.len() {
        let n = wait(|| files.contents(new.cluster, new.entry.size, got as u64, &mut buffer))?;
        if n == 0 || data.get(got..got + n) != Some(&buffer[..n]) {
            return Ok(false);
        }
        got += n;
        alive();
    }
    wait(|| files.rename(aside, to))?;
    wait(|| files.tidy())?;
    alive();
    let mut files = fresh()?;
    let there = wait(|| files.find(to))?;
    Ok((there.cluster, there.entry.size) == (new.cluster, new.entry.size))
}

/// Asks until there is an answer.
pub fn wait<T, E>(mut ask: impl FnMut() -> Answer<T, E>) -> Result<T, Error<E>> {
    loop {
        if let Poll::Ready(done) = ask() {
            return done;
        }
    }
}
