//! The network of this computer for a `Fake`. Every address leads to this computer, so that a server here can stand for one out there.

use flyback_home::{Ask, Fault, Ipv4Addr, LineId, Link, Net, News, Reply, SocketAddrV4, Stage, Way};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{ErrorKind, Read, Write},
    net::{TcpStream, UdpSocket},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, mpsc::{Receiver, TryRecvError, channel}},
};

/// OpenSSH's own, as `sshd` starts it.
pub fn sftp_server() -> Option<&'static str> {
    ["/usr/lib/ssh/sftp-server", "/usr/lib/openssh/sftp-server"].into_iter().find(|p| std::path::Path::new(p).exists())
}

/// Nothing is there yet. A turn of the shell is a millisecond for it, so this is what a server that gets no processor for a while has until the shell loses its
/// patience: 50 us were 0.3 s where it waits for 3.
fn calm() {
    std::thread::sleep(std::time::Duration::from_micros(400));
}

/// A program at the other end, that speaks through its pipes.
struct Program {
    child: Child,
    says: Receiver<Vec<u8>>,
    /// Hangs up after so many bytes.
    most: usize,
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub struct Sockets {
    programs: BTreeMap<u32, Program>,
    /// Where the home of the other side is.
    pub home: String,
    /// Its lines break off after so many bytes.
    pub most: Option<usize>,
    /// What it asks before it lets anybody in.
    pub asks: Vec<Ask>,
    pub calls: Arc<Mutex<Vec<String>>>,
    /// The names that a line with TLS was opened for.
    pub secure: Arc<Mutex<Vec<String>>>,
    /// What the certificates of servers in Gemini look like: whoever changes it is another one.
    pub print: Arc<Mutex<u8>>,
    /// Lines that still have to tell it.
    prints: BTreeSet<u32>,
    lines: BTreeMap<u32, (Option<TcpStream>, Stage)>,
    packets: BTreeMap<u32, UdpSocket>,
    last: u32,
}

impl Sockets {
    fn failed(&mut self, why: Fault) -> LineId {
        self.last += 1;
        self.lines.insert(self.last, (None, Stage::Failed(why)));
        LineId(self.last)
    }
}

impl Net for Sockets {
    fn link(&self) -> Option<Link> {
        Some(Link { address: Ipv4Addr::new(192, 168, 7, 2), prefix: 24, router: None, names: vec![], mac: [2; 6] })
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        if let Way::Files { to, host, user } = &way {
            self.last += 1;
            self.calls.lock().unwrap().push(format!("{user}@{host} {to}"));
            let mut child = Command::new(sftp_server().unwrap()).args(["-d", &self.home]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            let (mut out, (tell, says)) = (child.stdout.take().unwrap(), channel());
            std::thread::spawn(move || {
                let mut data = [0; 8192];
                while let Ok(n @ 1..) = out.read(&mut data) {
                    if tell.send(data[..n].to_vec()).is_err() {
                        break;
                    }
                }
            });
            self.programs.insert(self.last, Program { child, says, most: self.most.unwrap_or(usize::MAX) });
            let stage = self.asks.first().map_or(Stage::Open(Some(*to)), |a| Stage::Asks(a.clone()));
            self.lines.insert(self.last, (None, stage));
            return Ok(LineId(self.last));
        }
        // As if there were TLS on it: here it is only about what the shell makes of it.
        let way = match way {
            Way::Tls { to, .. } | Way::Private { to, .. } if to.ip().octets()[3] == 60 => return Ok(self.failed(Fault::Certificate("its certificate has expired".into()))),
            Way::Tls { to, .. } | Way::Private { to, .. } if to.ip().octets()[3] == 35 => return Ok(self.failed(Fault::Secure("no https: https.app is missing".into()))),
            Way::Tls { to, host } | Way::Private { to, host } => {
                self.secure.lock().unwrap().push(host);
                Way::Tcp(to)
            }
            Way::Trust { to, host } => {
                self.secure.lock().unwrap().push(host);
                self.prints.insert(self.last + 1);
                Way::Tcp(to)
            }
            way => way,
        };
        if let Way::Udp(_) = way {
            self.last += 1;
            let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
            socket.set_nonblocking(true).unwrap();
            self.packets.insert(self.last, socket);
            self.lines.insert(self.last, (None, Stage::Open(None)));
            return Ok(LineId(self.last));
        }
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
        if let Some(p) = self.programs.get_mut(&line.0) {
            return p.child.stdin.as_mut().unwrap().write(data).unwrap_or(0);
        }
        self.lines.get_mut(&line.0).and_then(|l| l.0.as_mut()?.write(data).ok()).unwrap_or(0)
    }

    fn news(&mut self, line: LineId) -> Option<News> {
        if let Some(socket) = self.packets.get(&line.0) {
            let mut data = vec![0; 2000];
            let Ok((n, from)) = socket.recv_from(&mut data) else {
                calm();
                return None;
            };
            data.truncate(n);
            return Some(News::Packet { from: SocketAddrV4::new(Ipv4Addr::new(192, 168, 7, 9), from.port()), data, at: 0 });
        }
        let (socket, stage) = self.lines.get_mut(&line.0)?;
        if let Some(p) = self.programs.get_mut(&line.0) {
            match p.says.try_recv() {
                Ok(mut data) if p.most > 0 => {
                    data.truncate(p.most);
                    p.most -= data.len();
                    return Some(News::Bytes(data, false));
                }
                Err(TryRecvError::Empty) => calm(),
                _ => *stage = Stage::Ended(None),
            }
            return None;
        }
        if self.prints.remove(&line.0) {
            return Some(News::Bytes(vec![*self.print.lock().unwrap(); 32], false));
        }
        let mut data = vec![0; 4096];
        match socket.as_mut()?.read(&mut data) {
            Ok(0) => *stage = Stage::Ended(None),
            Ok(n) => return Some(News::Bytes(data[..n].to_vec(), false)),
            Err(e) if e.kind() == ErrorKind::WouldBlock => calm(),
            Err(e) => *stage = Stage::Failed(Fault::Other(e.to_string())),
        }
        None
    }

    fn send_to(&mut self, line: LineId, to: SocketAddrV4, data: &[u8], _: Option<u8>) -> Option<u64> {
        self.packets.get(&line.0)?.send_to(data, ("127.0.0.1", to.port())).ok().map(|_| 0)
    }

    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }

    fn finish(&mut self, line: LineId) {
        if let Some((Some(socket), _)) = self.lines.get(&line.0) {
            let _ = socket.shutdown(std::net::Shutdown::Write);
        }
    }
    fn answer(&mut self, line: LineId, reply: Reply) {
        self.calls.lock().unwrap().push(format!("{reply:?}"));
        if let Some(line) = self.lines.get_mut(&line.0) {
            line.1 = if reply == Reply::No { Stage::Failed(Fault::Other("no".into())) } else { Stage::Open(None) };
        }
    }
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}

    fn close(&mut self, line: LineId) {
        self.lines.remove(&line.0);
        self.packets.remove(&line.0);
        self.programs.remove(&line.0);
    }
}
