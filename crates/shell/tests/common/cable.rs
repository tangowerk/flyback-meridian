//! A drive at the USB port, as the shell sees it: for the tests of `floppy`, and for the attack.

use flyback_floppy::{Format, sim::{Cable, HZ}};
use flyback_home::{Fault, Ipv4Addr, LineId, Link, Net, News, Reply, SocketAddrV4, Stage, Way};
use std::{cell::RefCell, rc::Rc};

#[derive(Default)]
pub struct Port {
    /// The line to it, and how often one was opened.
    pub open: Option<u32>,
    pub last: u32,
}

/// The same as in the kernel: one line at a time, and whoever opens it ends what the device was at.
pub struct Plug(pub Option<Cable>, pub Rc<RefCell<Port>>);

impl Net for Plug {
    fn link(&self) -> Option<Link> {
        None
    }
    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        if way != Way::Floppy {
            return Err(Fault::Other("no network".into()));
        }
        let port = &mut *self.1.borrow_mut();
        let Some(cable) = self.0.as_ref().filter(|c| !c.sim.borrow().is_gone()) else { return Err(Fault::Other("no Greaseweazle is plugged in".into())) };
        if port.open.is_some() {
            return Err(Fault::Other("another command has the drives".into()));
        }
        cable.sim.borrow_mut().clear();
        port.last += 1;
        port.open = Some(port.last);
        Ok(LineId(port.last))
    }
    fn stage(&mut self, line: LineId) -> Stage {
        let gone = self.0.as_ref().is_none_or(|c| c.sim.borrow().is_gone()) || self.1.borrow().open != Some(line.0);
        if gone { Stage::Failed(Fault::Other("it is gone".into())) } else { Stage::Open(None) }
    }
    fn send(&mut self, _: LineId, data: &[u8]) -> usize {
        // Never all at once.
        let n = data.len().min(30_000);
        self.0.as_ref().unwrap().sim.borrow_mut().take(&data[..n]);
        n
    }
    fn send_to(&mut self, _: LineId, _: SocketAddrV4, _: &[u8], _: Option<u8>) -> Option<u64> {
        None
    }
    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }
    fn news(&mut self, _: LineId) -> Option<News> {
        let some = self.0.as_ref()?.sim.borrow_mut().give(64 << 10);
        (!some.is_empty()).then_some(News::Bytes(some, false))
    }
    fn answer(&mut self, _: LineId, _: Reply) {}
    fn resize(&mut self, _: LineId, _: (u16, u16)) {}
    fn finish(&mut self, _: LineId) {}
    fn close(&mut self, line: LineId) {
        let port = &mut *self.1.borrow_mut();
        if port.open == Some(line.0) {
            port.open = None;
        }
    }
}

/// As another computer would have written it.
pub fn insert(cable: &Cable, format: &Format, data: &[u8]) {
    let sim = &mut *cable.sim.borrow_mut();
    for cylinder in 0..format.cylinders {
        for head in 0..format.heads {
            let bits = format.lay(cylinder, head, &data[format.place(cylinder, head)], *b"AB");
            let turn = HZ / 5;
            sim.put((cylinder * if format.wide { 2 } else { 1 }, head), &format.turn(&bits, cylinder, turn, HZ));
        }
    }
}
