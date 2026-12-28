//! The network's side of the shell for others (crates/remote): its sockets.

use crate::time;
use alloc::{string::{String, ToString}, vec};
use luneo_beam_home::Door;
use luneo_beam_remote::{LINES, PORT, Remote, Wire};
use smoltcp::iface::{SocketHandle, SocketSet};
use smoltcp::socket::tcp::{Socket, SocketBuffer, State};
use smoltcp::time::Duration;

const RECEIVE: usize = 8 << 10;
const SEND: usize = 32 << 10;
/// Whoever is silent gets asked, and is gone without an answer.
const ASK: Duration = Duration::from_secs(10);
const GONE: Duration = Duration::from_secs(30);

pub struct Sockets {
    all: [SocketHandle; LINES],
    next: usize,
}

impl Sockets {
    /// Once: their memory stays.
    pub fn new(sockets: &mut SocketSet) -> Self {
        let buffer = |n| SocketBuffer::new(vec![0u8; n].leak());
        Self { all: core::array::from_fn(|_| sockets.add(Socket::new(buffer(RECEIVE), buffer(SEND)))), next: 0 }
    }

    /// One of them in every turn of the main loop: a key exchange takes a millisecond, and several could come at once.
    pub fn poll(&mut self, sockets: &mut SocketSet, remote: &mut Remote, door: &Door) {
        self.next = (self.next + 1) % LINES;
        remote.wire(self.next, &mut Net(sockets.get_mut(self.all[self.next])), door, &time::micros);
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
