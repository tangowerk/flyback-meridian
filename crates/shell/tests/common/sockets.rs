//! The network of this computer for a `Fake`. Every address leads to this computer, so that a server here can stand for one out there.

use luneo_beam_home::{Fault, Ipv4Addr, LineId, Link, Net, News, Reply, SocketAddrV4, Stage, Way};
use std::{
    collections::BTreeMap,
    io::{ErrorKind, Read, Write},
    net::TcpStream,
};

#[derive(Default)]
pub struct Sockets {
    lines: BTreeMap<u32, (Option<TcpStream>, Stage)>,
    last: u32,
}

impl Net for Sockets {
    fn link(&self) -> Option<Link> {
        Some(Link { address: Ipv4Addr::new(192, 168, 7, 2), prefix: 24, router: None, names: vec![], mac: [2; 6] })
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        let Way::Tcp(to) = way else { return Err(Fault::Other("only TCP here".into())) };
        self.last += 1;
        let line = match TcpStream::connect(("127.0.0.1", to.port())) {
            Ok(socket) => {
                socket.set_nonblocking(true).unwrap();
                (Some(socket), Stage::Open(Some(to)))
            }
            Err(_) => (None, Stage::Failed(Fault::Other("nobody listens there".into()))),
        };
        self.lines.insert(self.last, line);
        Ok(LineId(self.last))
    }

    fn stage(&mut self, line: LineId) -> Stage {
        self.lines.get(&line.0).map_or(Stage::Failed(Fault::NotFound), |l| l.1.clone())
    }

    fn send(&mut self, line: LineId, data: &[u8]) -> usize {
        self.lines.get_mut(&line.0).and_then(|l| l.0.as_mut()?.write(data).ok()).unwrap_or(0)
    }

    fn news(&mut self, line: LineId) -> Option<News> {
        let (socket, stage) = self.lines.get_mut(&line.0)?;
        let mut data = vec![0; 4096];
        match socket.as_mut()?.read(&mut data) {
            Ok(0) => *stage = Stage::Ended(None),
            Ok(n) => return Some(News::Bytes(data[..n].to_vec(), false)),
            Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(std::time::Duration::from_micros(50)),
            Err(e) => *stage = Stage::Failed(Fault::Other(e.to_string())),
        }
        None
    }

    fn send_to(&mut self, _: LineId, _: SocketAddrV4, _: &[u8], _: Option<u8>) -> Option<u64> {
        None
    }

    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }

    fn finish(&mut self, _: LineId) {}
    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}

    fn close(&mut self, line: LineId) {
        self.lines.remove(&line.0);
    }
}
