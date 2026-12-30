//! Whose question about files the world gets next. Those about different volumes are open side by side, so that nobody waits for somebody else's
//! slow stick; those about one volume come one after another.

use crate::{LINES, files::Files, line::Line};
use alloc::{string::String, vec::Vec};
use luneo_beam_home::World;

/// Requests in a row from one connection: going from one file to another costs the card a few writes, and they are slow.
const ROW: usize = 16;

/// See `World::queue`.
type Place = Option<u32>;

fn clash(a: Place, b: Place) -> bool {
    a.is_none() || b.is_none() || a == b
}

#[derive(Default)]
pub struct Queue {
    files: [Option<Files>; LINES],
    /// Where the question is that somebody has begun, and has to ask until there is an answer.
    begun: [Option<Place>; LINES],
    /// Of this place, and how many answers in a row somebody got from there.
    rows: [Option<(Place, usize)>; LINES],
    /// When it was somebody's turn the last time.
    served: [u64; LINES],
    count: u64,
    /// Halves of files of those who are gone, and where the last one of them is being removed.
    litter: Vec<String>,
    clears: Option<Place>,
}

impl Queue {
    pub fn open(&mut self, i: usize) {
        self.files[i].get_or_insert_default();
    }

    /// Somebody is gone. What was begun is over with it, as with everybody who doesn't come back for an answer.
    pub fn close(&mut self, i: usize) {
        if let Some(mut files) = self.files[i].take() {
            let mut new = files.litter();
            // The last one may just be under way.
            let at = self.litter.len() - usize::from(self.clears.is_some());
            self.litter.splice(at..at, new.drain(..));
        }
        (self.begun[i], self.rows[i]) = (None, None);
    }

    /// Whether this one still waits for an answer.
    fn is_busy(&self, i: usize) -> bool {
        self.files[i].as_ref().is_some_and(Files::is_asking)
    }

    /// Once in every turn. At most one answer for each.
    pub fn turn(&mut self, lines: &mut [Option<Line>; LINES], world: &mut dyn World) {
        // What was begun goes on, whatever became of who may do what.
        let mut done = [false; LINES];
        for i in 0..LINES {
            if let Some(place) = self.begun[i] {
                done[i] = true;
                self.ask(i, place, lines, world);
            }
        }
        // Where nobody else may begin: somebody is there, or comes before them.
        let mut taken: Vec<Place> = self.begun.iter().copied().flatten().collect();
        if let Some(path) = self.litter.last() {
            let place = self.clears.unwrap_or_else(|| world.queue(path));
            if self.clears.is_some() || !taken.iter().any(|t| clash(*t, place)) {
                self.clears = Some(place);
                if world.remove(path).is_ready() {
                    self.litter.pop();
                    self.clears = None;
                }
            }
            taken.push(place);
        }
        let mut order: [usize; LINES] = core::array::from_fn(|i| i);
        // Whoever has a row goes on with it.
        order.sort_by_key(|i| (self.rows[*i].is_none(), self.served[*i]));
        for i in order {
            let (Some(line), Some(files)) = (&mut lines[i], &mut self.files[i]) else { continue };
            // Not one that doesn't take its answers.
            let may = line.who().is_some_and(|w| world.door().finds(&w.key).is_some());
            if may && files.wants_more() {
                files.feed(core::mem::take(&mut line.input));
            }
            if !may || line.room() == 0 {
                self.rows[i] = None;
                continue;
            }
            if done[i] {
                // No more for it in this turn. But where it has a row it stays the next one, if it has something to ask already.
                self.rows[i].take_if(|_| !files.is_asking() && !files.is_ready());
                taken.extend(self.rows[i].map(|r| r.0));
                continue;
            }
            match files.read() {
                Ok(Some(reply)) => {
                    line.say(&reply);
                    continue;
                }
                Ok(None) => (),
                Err(()) => {
                    line.end(1);
                    continue;
                }
            }
            let Some(path) = files.wants() else {
                self.rows[i] = None;
                if line.heard_all {
                    line.end(0);
                }
                continue;
            };
            let place = world.queue(&path);
            if !taken.iter().any(|t| clash(*t, place)) {
                self.count += 1;
                self.served[i] = self.count;
                // Somebody else's row there is over.
                for (_, row) in self.rows.iter_mut().enumerate().filter(|(j, _)| *j != i) {
                    row.take_if(|r| clash(r.0, place));
                }
                self.ask(i, place, lines, world);
            }
            taken.push(place);
        }
    }

    fn ask(&mut self, i: usize, place: Place, lines: &mut [Option<Line>; LINES], world: &mut dyn World) {
        let Some(files) = &mut self.files[i] else { return };
        let reply = files.ask(world);
        self.begun[i] = self.is_busy(i).then_some(place);
        if let (Some(reply), Some(line)) = (reply, &mut lines[i]) {
            line.say(&reply);
            let n = self.rows[i].filter(|r| r.0 == place).map_or(0, |r| r.1) + 1;
            self.rows[i] = (n < ROW).then_some((place, n));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{common::Fake, files::Reply};
    use luneo_beam_home::{Kind, Known};

    /// PCs that each upload one file, always with some requests ahead, as `scp` does.
    struct Uploads {
        queue: Queue,
        lines: [Option<Line>; LINES],
        world: Fake,
        paths: Vec<&'static str>,
        /// Pieces that each has sent, and those that were answered.
        sent: [u32; LINES],
        done: [u32; LINES],
        heard: Vec<(usize, u32)>,
    }

    fn piece(who: usize, n: u32) -> Vec<u8> {
        [&(who as u32).to_be_bytes()[..], &n.to_be_bytes()].concat()
    }

    impl Uploads {
        fn new(paths: &[&'static str], slow: u64) -> Self {
            let mut world = Fake::empty();
            world.apart = Some(("SLOW", slow));
            ["/usb", "/usb/SLOW", "/usb/FAST", "/usb/OTHER", "/games"].iter().for_each(|f| world.put(f, Kind::Folder, b""));
            let known = |i: usize| Known { key: [i as u8; 32], print: String::new(), name: format!("pc{i}") };
            world.door.known = (0..LINES).map(known).collect();
            let mut all = Self { queue: Queue::default(), lines: core::array::from_fn(|i| paths.get(i).map(|_| Line::of(known(i)))), world, paths: paths.to_vec(), sent: [0; LINES], done: [0; LINES], heard: Vec::new() };
            for (i, path) in paths.iter().enumerate() {
                all.queue.open(i);
                all.lines[i].as_mut().unwrap().input = Reply::new(3, u32::MAX).string(path.as_bytes()).number(2 | 8 | 16).number(0).done();
                while all.said(i).is_none() {
                    all.queue.turn(&mut all.lines, &mut all.world);
                }
            }
            all
        }

        /// Kind and number of the next answer.
        fn said(&mut self, i: usize) -> Option<(u8, u32)> {
            let said = self.lines[i].as_mut()?.take_said();
            let id = said.get(5..9)?.try_into().ok()?;
            assert_eq!(said.len(), 4 + u32::from_be_bytes(said[..4].try_into().unwrap()) as usize, "more than one answer in a turn");
            Some((said[4], u32::from_be_bytes(id)))
        }

        fn turn(&mut self) {
            for i in 0..self.paths.len() {
                while self.sent[i] < self.done[i] + 4 {
                    let n = self.sent[i];
                    if let Some(line) = &mut self.lines[i] {
                        line.input.extend(Reply::new(6, n).string(&0u32.to_be_bytes()).long(n as u64 * 8).string(&piece(i, n)).done());
                    }
                    self.sent[i] += 1;
                }
            }
            self.queue.turn(&mut self.lines, &mut self.world);
            // Whoever was heard last goes on before somebody else begins.
            let last = self.heard.last().map(|h| h.0);
            for i in last.into_iter().chain((0..self.paths.len()).filter(|i| Some(*i) != last)) {
                if let Some((kind, id)) = self.said(i) {
                    assert_eq!((kind, id), (101, self.done[i]), "answers in their order");
                    self.done[i] += 1;
                    self.heard.push((i, id));
                }
            }
        }

        fn check(&self) {
            for (i, path) in self.paths.iter().enumerate().filter(|(i, _)| self.lines[*i].is_some()) {
                let want: Vec<u8> = (0..self.done[i]).flat_map(|n| piece(i, n)).collect();
                assert!(self.world.nodes[&path.to_lowercase()].data.starts_with(&want), "{path}");
            }
        }
    }

    #[test]
    fn a_slow_volume_holds_up_nobody_else() {
        let mut all = Uploads::new(&["/usb/SLOW/a.bin", "/usb/FAST/b.bin", "/games/c.bin"], 200);
        (0..4000).for_each(|_| all.turn());
        all.check();
        assert!((15..25).contains(&all.done[0]), "{:?}", all.done);
        // The card isn't a volume of its own in this world: it waits for all others, and they for it, but everybody gets on.
        assert!(all.done[1] >= ROW as u32 && all.done[2] >= ROW as u32, "{:?}", all.done);
        let mut all = Uploads::new(&["/usb/SLOW/a.bin", "/usb/FAST/b.bin", "/usb/OTHER/c.bin"], 200);
        (0..4000).for_each(|_| all.turn());
        all.check();
        assert!(all.done[0] > 15 && all.done[1] > 1000 && all.done[2] > 1000, "{:?}", all.done);
    }

    #[test]
    fn those_on_one_volume_take_turns() {
        let mut all = Uploads::new(&["/usb/FAST/a.bin", "/usb/FAST/b.bin", "/usb/SLOW/c.bin", "/usb/FAST/d.bin"], 50);
        all.heard.clear();
        (0..4000).for_each(|_| all.turn());
        all.check();
        let fast: Vec<usize> = all.heard.iter().map(|h| h.0).filter(|i| *i != 2).collect();
        let rows: Vec<&[usize]> = fast.chunk_by(|a, b| a == b).collect();
        assert!(rows.len() > 20 && rows[1..rows.len() - 1].iter().all(|r| r.len() == ROW), "{:?}", rows.iter().map(|r| (r[0], r.len())).collect::<Vec<_>>());
        assert!(rows.windows(3).all(|r| r[0][0] != r[2][0]), "everybody in turn");
        assert!(all.done[2] > 40);
    }

    /// Somebody goes in the middle of a question: the others go on, and what it had begun beside an old file is removed.
    #[test]
    fn whoever_is_gone_leaves_nothing() {
        for turns in 0..60 {
            let mut all = Uploads::new(&["/usb/SLOW/a.bin", "/usb/FAST/b.bin"], 7);
            (0..turns).for_each(|_| all.turn());
            // The same once more, over what is there now.
            all.world.put("/usb/SLOW/old.bin", Kind::File, b"old");
            let known = all.lines[0].as_ref().unwrap().who().unwrap().clone();
            all.queue.close(0);
            all.queue.open(0);
            let line = all.lines[0].insert(Line::of(known));
            line.input = Reply::new(3, 1).string(b"/usb/SLOW/old.bin").number(2 | 8 | 16).number(0).done();
            all.paths[0] = "/usb/SLOW/old.bin";
            // Not sent any more by `turn`.
            (all.sent[0], all.done[0]) = (u32::MAX, u32::MAX - 4);
            for _ in 0..turns {
                all.queue.turn(&mut all.lines, &mut all.world);
                all.lines.iter_mut().flatten().for_each(|l| _ = l.take_said());
            }
            all.queue.close(0);
            all.lines[0] = None;
            for _ in 0..3000 {
                all.queue.turn(&mut all.lines, &mut all.world);
            }
            assert!(all.queue.litter.is_empty() && !all.world.nodes.keys().any(|k| k.contains(".sent")), "{turns}");
            assert_eq!(all.world.nodes["/usb/slow/old.bin"].data, b"old");
        }
    }
}
