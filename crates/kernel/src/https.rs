//! Between the lines that want https (crates/net, secure.rs) and the helper that knows TLS (crates/https). That one is a file on the card, read when the first line needs it, and a
//! guest on core 3 ("the clerk", cores.rs). Core 0 only carries bytes: at most one question in a turn, 32 KB there and 96 KB back.

use crate::{card::{Shelf, User}, cores, date, println, rng, time};
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::task::{Poll, ready};
use flyback_package::App;
use flyback_home::NO_HTTPS;
use flyback_net::Lines;
use flyback_secure::{FILE, FRESH, MOST_ASK, NAME};
use sha2::{Digest, Sha256};

const PIECE: usize = 16 << 10;
/// The chip needs far less for its first numbers.
const NOISE_US: u64 = 1_000_000;

#[derive(Default)]
pub struct Https {
    state: State,
    noise: Noise,
    /// Greatest time that core 3 took for a question, that for all, and how many there were, for the log.
    slowest: u64,
    spent: u64,
    asked: u64,
    since: u64,
}

#[derive(Default)]
enum State {
    /// Nobody has needed it yet, or it is gone.
    #[default]
    Away,
    Reads { path: String, len: usize, file: Vec<u8>, sum: Sha256 },
    /// Is it Flyback's own? Whatever people say to others goes through it.
    Asks(Vec<u8>, [u8; 32]),
    Whole(Vec<u8>),
    Moves,
    Ready,
    /// A question that core 3 had no time for yet.
    Waits(Vec<u8>),
    Works,
}

/// Random numbers, collected without waiting for them.
#[derive(Default)]
struct Noise {
    next: [u8; FRESH],
    have: usize,
    /// The last whole ones, and whether they were given out.
    whole: Option<([u8; FRESH], bool)>,
    since: Option<u64>,
}

impl Noise {
    fn poll(&mut self) {
        if matches!(self.whole, Some((_, false))) {
            return;
        }
        self.have += rng::some(&mut self.next[self.have..]);
        if self.have == FRESH {
            (self.whole, self.have) = (Some((self.next, false)), 0);
        }
    }

    /// Whether to ask at all: only with numbers, or when it is clear that there are none.
    fn is_ready(&mut self) -> bool {
        let since = *self.since.get_or_insert_with(time::micros);
        self.whole.is_some() || time::micros() > since + NOISE_US
    }

    fn take(&mut self) -> Option<[u8; FRESH]> {
        self.whole.as_mut().map(|(whole, given)| {
            *given = true;
            *whole
        })
    }
}

impl Https {
    /// Call in every turn, after `cores::check`.
    pub fn turn(&mut self, lines: &mut Lines, shelf: &mut Shelf) {
        if let Some(why) = cores::clerk_failed() {
            println!("https: the helper is gone: {why}");
            return self.lose(lines, "the helper for https has crashed", false);
        }
        self.noise.poll();
        match core::mem::take(&mut self.state) {
            State::Away if lines.wants_helper() => {
                if !cores::has_clerk() {
                    return self.lose(lines, "not all processors work", true);
                }
                match self.find(shelf) {
                    Poll::Ready(Ok(state)) => self.state = state,
                    Poll::Ready(Err(why)) => self.lose(lines, &why, true),
                    Poll::Pending => {}
                }
            }
            State::Away => {}
            State::Reads { path, len, mut file, mut sum } => {
                let mut piece = [0; PIECE];
                let n = PIECE.min(len - file.len());
                match shelf.at(User::Https, &path, |t, p| t.read(p, file.len() as u64, &mut piece[..n])) {
                    Poll::Pending => {}
                    Poll::Ready(Ok(got)) if got > 0 => {
                        sum.update(&piece[..got]);
                        file.extend_from_slice(&piece[..got]);
                    }
                    Poll::Ready(why) => return self.lose(lines, &format!("{path}: {}", why.err().map_or("too short".to_string(), |w| w.to_string())), true),
                }
                self.state = if file.len() < len { State::Reads { path, len, file, sum } } else { State::Asks(file, sum.finalize().into()) };
            }
            State::Asks(file, sum) => match shelf.is_ours(NAME, &sum) {
                Poll::Pending => self.state = State::Asks(file, sum),
                Poll::Ready(true) => self.state = State::Whole(file),
                Poll::Ready(false) => {
                    let why = App::read(&file).map_or_else(|why| format!(": {why}"), |_| " came neither with this Flyback nor with an update: update Flyback again".to_string());
                    self.lose(lines, &format!("{FILE}.app{why}"), true);
                }
            },
            State::Whole(mut file) => self.state = if cores::load_clerk(&mut file) { State::Moves } else { State::Whole(file) },
            State::Moves => match cores::clerk_answer().map(|_| cores::clerk_moved()) {
                None => self.state = State::Moves,
                Some(Ok(())) => {
                    println!("https: the helper is there");
                    self.state = State::Ready;
                }
                Some(Err(why)) => self.lose(lines, &format!("{FILE}.app: {why}"), true),
            },
            State::Ready if self.noise.is_ready() => {
                let mut question = Vec::with_capacity(MOST_ASK);
                let noise = &mut self.noise;
                let asks = lines.question(Some(date::now()), || noise.take(), &mut question);
                self.state = if asks { self.ask(question) } else { State::Ready };
            }
            State::Ready => self.state = State::Ready,
            State::Waits(question) => self.state = self.ask(question),
            State::Works => match cores::clerk_answer() {
                None => self.state = State::Works,
                Some(answer) => {
                    let took = time::micros() - self.since;
                    self.slowest = self.slowest.max(took);
                    self.spent += took;
                    self.asked += 1;
                    self.state = State::Ready;
                    if let Err(why) = lines.answered(answer) {
                        println!("https: the helper answers nonsense: {why:?}");
                        let why = if why == flyback_secure::Wrong::Version { "the helper for https is of another Flyback: update again" } else { "the helper for https is confused" };
                        self.lose(lines, why, false);
                    }
                    if !lines.wants_helper() {
                        println!("https: {} questions in {} us, {} us for the longest", core::mem::take(&mut self.asked), core::mem::take(&mut self.spent), core::mem::take(&mut self.slowest));
                    }
                }
            },
        }
    }

    fn ask(&mut self, question: Vec<u8>) -> State {
        self.since = time::micros();
        if cores::ask_clerk(&question) { State::Works } else { State::Waits(question) }
    }

    /// `all`: also for those that it hasn't heard of. Whoever calls next looks for it anew: somebody may have copied the file meanwhile.
    fn lose(&mut self, lines: &mut Lines, why: &str, all: bool) {
        self.state = State::Away;
        if all {
            println!("https: {why}");
            return lines.lose(&format!("{NO_HTTPS}{why}"), all);
        }
        lines.lose(why, all);
    }

    fn find(&mut self, shelf: &mut Shelf) -> Poll<Result<State, String>> {
        let Ok(Some(file)) = ready!(shelf.app(FILE)) else {
            return Poll::Ready(Err(shelf.remark(FILE).unwrap_or(format!("{FILE}.app is missing"))));
        };
        if let Err(why) = file.fits {
            return Poll::Ready(Err(shelf.remark(FILE).unwrap_or(why.to_string())));
        }
        let len = file.parts.program;
        Poll::Ready(Ok(State::Reads { path: file.path, len, file: Vec::with_capacity(len), sum: Sha256::new() }))
    }
}
