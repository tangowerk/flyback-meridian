//! The network's side of the shell for others (crates/remote): its sockets.

use crate::time;
use alloc::{string::{String, ToString}, vec};
use luneo_beam_home::Door;
use luneo_beam_remote::{LINES, PORT, Remote, Wire};
use smoltcp::iface::{SocketHandle, SocketSet};
use smoltcp::socket::tcp::{Socket, SocketBuffer, State};
use smoltcp::time::Duration;

/// A PC that copies files here fills it while a packet is opened or stored; when it is full, the PC waits. All of them together have
/// fewer packets than the network card has room for (256).
const RECEIVE: usize = 64 << 10;
const SEND: usize = 128 << 10;
/// Packets for the network in one turn while more than one waits: a file on its way to a PC.
const PACKETS: usize = 16;
/// Whoever is silent gets asked, and is gone without an answer.
const ASK: Duration = Duration::from_secs(10);
const GONE: Duration = Duration::from_secs(30);

pub struct Sockets {
    all: [SocketHandle; LINES],
    next: usize,
    /// Every other turn is for whoever has sent something.
    turn: bool,
}

impl Sockets {
    /// Once: their memory stays.
    pub fn new(sockets: &mut SocketSet) -> Self {
        let buffer = |n| SocketBuffer::new(vec![0u8; n].leak());
        Self { all: core::array::from_fn(|_| sockets.add(Socket::new(buffer(RECEIVE), buffer(SEND)))), next: 0, turn: false }
    }

    /// How many packets may go in this turn: usually a socket sends one.
    pub fn packets(&self, sockets: &SocketSet) -> usize {
        if self.all.iter().any(|s| sockets.get::<Socket>(*s).send_queue() > 1460) { PACKETS } else { 1 }
    }

    /// One of them in every turn of the main loop: a key exchange takes a millisecond, and several could come at once.
    pub fn poll(&mut self, sockets: &mut SocketSet, remote: &mut Remote, door: &Door) {
        self.turn = !self.turn;
        let mut all = (1..=LINES).map(|n| (self.next + n) % LINES);
        let has_sent = |i: &usize| sockets.get::<Socket>(self.all[*i]).can_recv();
        let i = all.clone().find(has_sent).filter(|_| self.turn).or(all.next()).unwrap_or(0);
        if !self.turn {
            self.next = i;
        }
        remote.wire(i, &mut Net(sockets.get_mut(self.all[i])), door, &time::micros);
    }
}

struct Net<'a, 'b>(&'a mut Socket<'b>);

impl Wire for Net<'_, '_> {
    fn is_open(&self) -> bool {
        self.0.is_active()
    }

    fn from(&self) -> String {
        self.0.remote_endpoint().map_or(String::new(), |e| e.addr.to_string())
    }

    fn listen(&mut self, on: bool) {
        if self.0.is_listening() == on && (on || !self.0.is_open()) {
            return;
        }
        // Also one that only waits for late packets.
        self.0.abort();
        if on && self.0.listen(PORT).is_ok() {
            self.0.set_keep_alive(Some(ASK));
            self.0.set_timeout(Some(GONE));
            self.0.set_nagle_enabled(false);
        }
    }

    fn receive(&mut self, take: &mut dyn FnMut(&[u8]) -> usize) {
        if self.0.can_recv() {
            let _ = self.0.recv(|bytes| (take(bytes), ()));
        }
    }

    fn send(&mut self, bytes: &[u8]) -> usize {
        self.0.send_slice(bytes).unwrap_or(0)
    }

    fn has_ended(&self) -> bool {
        self.0.state() != State::SynReceived && !self.0.may_recv()
    }

    fn close(&mut self) {
        self.0.close();
    }
}
