//! `telnet` and `ssh` to others: the terminal, its keys, questions, and files, against a computer that the test plays.
mod common;

use common::{Desk, Fake, flat};
use flyback_home::{Ask, Author, Caller, Cells, Fault, Host, Ipv4Addr, Kind, Letters, LineId, Link, Net, News, Part, Reply, Setting, SocketAddrV4, Stage, Use, Wants, Way};
use flyback_shell::{Button, Key, MouseAct, MouseButton};
use flyback_tty::transfer::{File, News as Told, Protocol, Transfer};
use std::{cell::RefCell, collections::VecDeque, rc::Rc, sync::Arc};

/// The other side.
struct There {
    way: Option<Way>,
    says: VecDeque<News>,
    heard: Vec<u8>,
    stage: Stage,
    /// After the answers to its questions.
    then: VecDeque<Stage>,
    replies: Vec<Reply>,
    open: bool,
    size: Option<(u16, u16)>,
    /// Takes nothing.
    deaf: bool,
}

#[derive(Clone)]
struct Net1(Rc<RefCell<There>>);

impl Net1 {
    fn say(&self, bytes: &[u8]) {
        self.0.borrow_mut().says.push_back(News::Bytes(bytes.into(), false));
    }

    fn heard(&self) -> Vec<u8> {
        std::mem::take(&mut self.0.borrow_mut().heard)
    }

    fn stage(&self, stage: Stage) {
        self.0.borrow_mut().stage = stage;
    }
}

impl Net for Net1 {
    fn link(&self) -> Option<Link> {
        Some(Link { address: Ipv4Addr::new(192, 0, 2, 17), prefix: 24, router: None, names: vec![], mac: [2; 6] })
    }

    fn open(&mut self, way: Way) -> Result<LineId, Fault> {
        let mut t = self.0.borrow_mut();
        assert!(!t.open);
        (t.way, t.open) = (Some(way), true);
        Ok(LineId(1))
    }

    fn stage(&mut self, _: LineId) -> Stage {
        self.0.borrow().stage.clone()
    }

    fn send(&mut self, _: LineId, data: &[u8]) -> usize {
        let n = if self.0.borrow().deaf { 0 } else { data.len().min(700) };
        self.0.borrow_mut().heard.extend(&data[..n]);
        n
    }

    fn send_to(&mut self, _: LineId, _: SocketAddrV4, _: &[u8], _: Option<u8>) -> Option<u64> {
        None
    }

    fn echo(&mut self, _: LineId, _: Ipv4Addr, _: u16, _: usize, _: Option<u8>) -> Option<u64> {
        None
    }

    fn news(&mut self, _: LineId) -> Option<News> {
        self.0.borrow_mut().says.pop_front()
    }

    fn finish(&mut self, _: LineId) {}

    fn answer(&mut self, _: LineId, reply: Reply) {
        let mut t = self.0.borrow_mut();
        t.replies.push(reply);
        t.stage = t.then.pop_front().unwrap();
    }

    fn resize(&mut self, _: LineId, size: (u16, u16)) {
        self.0.borrow_mut().size = Some(size);
    }

    fn close(&mut self, _: LineId) {
        assert!(std::mem::take(&mut self.0.borrow_mut().open), "closed twice");
    }
}

const TO: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(198, 51, 100, 7), 23);

fn desk() -> (Desk, Net1) {
    let net = Net1(Rc::new(RefCell::new(There { way: None, says: VecDeque::new(), heard: vec![], stage: Stage::Open(Some(TO)), then: VecDeque::new(), replies: vec![], open: false, size: None, deaf: false })));
    let mut world = Fake::new();
    world.net = Box::new(net.clone());
    (Desk::new(world, "/home", 80), net)
}

fn turns(d: &mut Desk, n: usize) {
    (0..n).for_each(|_| d.turn());
}

fn screen(d: &Desk) -> Arc<Cells> {
    let find = |p: &Part| if let Part::Cells(c) = p { Some(c.clone()) } else { None };
    d.shell.transcript().blocks.iter().rev().find_map(|b| b.parts.iter().find_map(find)).expect("no screen")
}

fn key(d: &mut Desk, with: &[u8], usage: u8) {
    with.iter().for_each(|w| d.shell.key(*w, true));
    d.shell.key(usage, true);
    d.shell.key(usage, false);
    with.iter().for_each(|w| d.shell.key(*w, false));
    turns(d, 40);
}

const CTRL: u8 = 0xE0;
const ALT: u8 = 0xE2;
const F9: u8 = 0x42;
const ENTER: u8 = 0x28;

fn is_over(d: &mut Desk, net: &Net1) {
    turns(d, 60);
    assert!(!d.shell.is_busy() && !d.shell.is_writing() && !net.0.borrow().open, "{}", d.last());
    assert_eq!(d.run("echo there"), "there");
}

#[test]
fn a_bbs() {
    let (mut d, net) = desk();
    net.say(b"\xFF\xFB\x01\xFF\xFB\x03\xFF\xFD\x18\x1B[2J\x1B[1;33;44mWelcome \xDB\xDB\x1B[0m\r\nName: ");
    d.shell.text("telnet 198.51.100.7\n");
    turns(&mut d, 200);
    assert_eq!(net.0.borrow().way, Some(Way::Tcp(TO)));
    assert_eq!(net.heard(), b"\xFF\xFD\x01\xFF\xFD\x03\xFF\xFB\x18");
    let s = screen(&d);
    assert_eq!((s.columns, s.rows, s.open, s.text(0), s.text(1), s.cursor), (80, 25, true, "Welcome ██".into(), "Name:".into(), Some((1, 6))));
    assert_eq!((s.colour(s.cells[0].ink), s.colour(s.cells[0].paper)), (0xFFFF55, 0x0000AA));
    assert_eq!(d.focus().as_deref(), Some("the screen"));
    // The keys go there, also those that mean something in the shell.
    for (with, usage) in [(&[][..], 4), (&[], 0x29), (&[], 0x52), (&[CTRL], 6), (&[ALT], 4), (&[], 0x2B), (&[], 0x3B), (&[], ENTER)] {
        key(&mut d, with, usage);
    }
    assert_eq!(net.heard(), b"a\x1B\x1B[A\x03\x1Ba\t\x1B[12~\r\0");
    // A remote has a few of them.
    d.shell.button(Button::Down, true);
    d.shell.button(Button::Down, false);
    d.shell.button(Button::Ok, true);
    d.shell.button(Button::Ok, false);
    turns(&mut d, 40);
    assert_eq!(net.heard(), b"\x1B[B\r\0");
    // Back asks; the letter of a button chooses it, Escape goes on.
    d.shell.button(Button::Back, true);
    turns(&mut d, 40);
    assert!(!screen(&d).open && d.last().ends_with("<Hang up> <Files> <Go on>"), "{}", d.last());
    key(&mut d, &[], 0x29);
    assert!(screen(&d).open && !d.last().contains("Hang up"));
    net.say(b"\r\nmore");
    turns(&mut d, 40);
    assert_eq!(screen(&d).text(2), "more");
    key(&mut d, &[], F9);
    key(&mut d, &[], 0x0B);
    assert!(d.last().ends_with("hung up") && !screen(&d).open, "{}", d.last());
    assert_eq!(net.heard(), b"");
    is_over(&mut d, &net);
}

#[test]
fn the_mouse_there() {
    let (mut d, net) = desk();
    d.shell.text("telnet -t xterm 198.51.100.7\n");
    turns(&mut d, 200);
    net.heard();
    let place = d.shell.transcript().focus.unwrap();
    let click = |d: &mut Desk, button| {
        for act in [MouseAct::Down(button), MouseAct::Up(button)] {
            assert!(d.shell.mouse_there(place, (2, 4), act));
        }
        turns(d, 40);
    };
    // Nobody there wants to know.
    click(&mut d, MouseButton::Left);
    d.shell.wheel(3);
    turns(&mut d, 40);
    assert_eq!(net.heard(), b"");
    // The wheel in a program that has the whole screen.
    net.say(b"\x1B[?1049h");
    turns(&mut d, 40);
    d.shell.wheel(-3);
    turns(&mut d, 40);
    assert_eq!(net.heard(), b"\x1B[B\x1B[B\x1B[B");
    net.say(b"\x1B[?1002h\x1B[?1006h");
    turns(&mut d, 40);
    click(&mut d, MouseButton::Right);
    assert_eq!(net.heard(), b"\x1B[<2;5;3M\x1B[<2;5;3m");
    // Of a way only its end counts, and only another cell is one.
    for column in [4, 5, 6, 7, 7] {
        d.shell.mouse_there(place, (2, column), MouseAct::Move(Some(MouseButton::Left)));
    }
    d.shell.wheel(6);
    turns(&mut d, 40);
    assert_eq!(net.heard(), b"\x1B[<32;8;3M\x1B[<64;8;3M\x1B[<64;8;3M");
    // Nobody any more: the right button asks, and then the mouse is the shell's.
    net.say(b"\x1B[?1002l");
    turns(&mut d, 40);
    click(&mut d, MouseButton::Right);
    assert!(d.last().ends_with("<Hang up> <Files> <Go on>"), "{}", d.last());
    assert!(!d.shell.mouse_there(place, (0, 0), MouseAct::Down(MouseButton::Left)));
    let hang_up = d.shell.transcript().focus.unwrap();
    assert!(d.shell.does(hang_up));
    d.shell.click(hang_up);
    is_over(&mut d, &net);
    assert!(!d.shell.mouse_there(place, (0, 0), MouseAct::Down(MouseButton::Left)));
}

#[test]
fn hanging_up() {
    // Enter ~ . as everywhere, but not in the middle of a line.
    let (mut d, net) = desk();
    d.shell.text("telnet 198.51.100.7 6400\n");
    turns(&mut d, 100);
    d.shell.text("a~.\n~~~x\n~.");
    is_over(&mut d, &net);
    assert_eq!(net.heard(), b"a~.\r~~x\r");
    // The other side does.
    d.shell.text("telnet 198.51.100.7:6400\n");
    turns(&mut d, 100);
    net.say(b"bye");
    net.stage(Stage::Ended(None));
    turns(&mut d, 60);
    assert!(d.last().starts_with("bye\n") && d.last().ends_with("The other side has hung up."), "{}", d.last());
    is_over(&mut d, &net);
    net.stage(Stage::Failed(Fault::Other("refused".into())));
    assert_eq!(d.run("telnet 198.51.100.7"), "telnet: 198.51.100.7: refused");
    for (line, says) in [("telnet", "which computer?"), ("telnet -t vt52 x", "ansi, petscii"), ("telnet 198.51.100.7 0", "a port is a number"), ("telnet 198.51.100.7 | cat", "somebody in front")] {
        assert!(d.run(line).contains(says), "{line}: {}", d.last());
    }
}

/// Each of its three letters moves or empties all of the screen. The main loop has its turns in between, and the keys are heard.
#[test]
fn one_who_never_stops() {
    let (mut d, net) = desk();
    d.shell.text("telnet 198.51.100.7\n");
    turns(&mut d, 100);
    net.say(&b"\x1Bc\n".repeat(20 << 10));
    net.say(b"the end");
    turns(&mut d, 8);
    assert_ne!(screen(&d).text(1), "the end");
    turns(&mut d, 60);
    assert_eq!(screen(&d).text(1), "the end");
    d.shell.text("\n~.");
    is_over(&mut d, &net);
}

#[test]
fn a_c64() {
    let (mut d, net) = desk();
    d.shell.text("telnet -t petscii 198.51.100.7 6400\n");
    turns(&mut d, 100);
    net.say(b"\x93\x05HELLO\r\x12\x1CA");
    turns(&mut d, 40);
    let s = screen(&d);
    assert_eq!((s.columns, s.letters, s.text(0), s.cells[40].letter as u32, s.colour(s.cells[40].ink)), (40, Letters::Petscii, "HELLO".into(), 0x81, 0x813338));
    d.shell.text("aB\n");
    key(&mut d, &[CTRL], 0x1E);
    key(&mut d, &[], 0x3C);
    assert_eq!(net.heard(), [0x41, 0xC2, 13, 144, 134]);
    d.shell.text("\n~.");
    is_over(&mut d, &net);
}

#[test]
fn who_doesnt_echo() {
    let (mut d, net) = desk();
    net.say(b"\xFF\xFD\x18> ");
    d.shell.text("telnet 198.51.100.7\n");
    turns(&mut d, 100);
    d.shell.text("look\n");
    turns(&mut d, 100);
    assert_eq!((screen(&d).text(0), screen(&d).cursor), ("> look".into(), Some((1, 0))));
}

/// Asks who we are, all the time, and never takes the answer.
#[test]
fn who_never_listens() {
    let (mut d, net) = desk();
    d.shell.text("telnet 198.51.100.7\n");
    turns(&mut d, 100);
    net.0.borrow_mut().deaf = true;
    for _ in 0..200 {
        net.say(&b"\x1b[c\xFF\xFD\x2A".repeat(1000));
        turns(&mut d, 2);
    }
    net.0.borrow_mut().deaf = false;
    net.heard();
    turns(&mut d, 2000);
    let heard = net.heard().len();
    assert!((1000..100_000).contains(&heard), "{heard}");
}

/// Plays the other side of a transfer until it is over; its files.
fn carry(d: &mut Desk, net: &Net1, mut t: Transfer, data: &[u8]) -> Vec<u8> {
    let mut got = vec![];
    for now in 0..20_000 {
        while let Some(news) = t.news() {
            match news {
                Told::File(_) => drop(t.take(0, now)),
                Told::Data(d) => got.extend(d),
                Told::Want { at, size, .. } => t.give(at, &data[at as usize..][..size], now),
                Told::Failed(why) => panic!("{why:?} at {now}, {} bytes: {} | {}", got.len(), status(d), d.last()),
                _ => (),
            }
        }
        let out = t.out();
        if !out.is_empty() {
            net.say(&out);
        }
        if t.is_over() {
            break;
        }
        d.turn();
        let heard = net.heard();
        if heard.is_empty() {
            t.turn(now);
        } else {
            t.feed(&heard, now);
        }
    }
    assert!(t.is_over(), "{} bytes: {} | {}", got.len(), status(d), d.last());
    // Punter says its last word three times, a second apart.
    turns(d, 3500);
    got
}

fn some(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + i / 256) as u8).collect()
}

fn status(d: &Desk) -> String {
    screen(d).status.iter().map(flat).collect()
}

#[test]
fn files_come_by_themselves() {
    let (mut d, net) = desk();
    d.shell.text("telnet 198.51.100.7\n");
    turns(&mut d, 100);
    let data = some(100_000);
    let file = |name: &str| File { name: name.into(), size: Some(100_000), kind: None };
    for expected in ["/home/x.d64", "/home/x 2.d64"] {
        carry(&mut d, &net, Transfer::send(Protocol::Zmodem, vec![file("../games/x.d64")], 0), &data);
        assert!(d.world.nodes[expected].data == data, "{expected}");
        assert!(status(&d).starts_with("x") && status(&d).contains("is here"), "{}", status(&d));
    }
    // After that it is a terminal again.
    net.say(b"\r\nDone.");
    turns(&mut d, 40);
    assert!(d.last().contains("Done."), "{}", d.last());
    d.shell.text("k");
    turns(&mut d, 40);
    assert_eq!((net.heard(), status(&d).contains("F9: files")), (b"k".to_vec(), true));
    // Stopped in the middle: nothing stays.
    let mut t = Transfer::send(Protocol::Zmodem, vec![file("y.d64")], 0);
    net.say(&t.out());
    turns(&mut d, 40);
    t.feed(&net.heard(), 0);
    net.say(&t.out());
    turns(&mut d, 40);
    t.feed(&net.heard(), 0);
    net.say(&t.out());
    t.out();
    while let Some(news) = t.news() {
        if let Told::Want { at, size, .. } = news {
            t.give(at, &data[..size], 0);
        }
    }
    net.say(&t.out());
    turns(&mut d, 40);
    assert!(status(&d).starts_with("Receiving y.d64, 8 %"), "{}", status(&d));
    key(&mut d, &[], 0x29);
    turns(&mut d, 60);
    assert!(status(&d).starts_with("Not done: stopped") && !d.world.has("/home/y.d64"), "{}", status(&d));
    t.feed(&net.heard(), 0);
    assert!(t.is_over());
    d.shell.text("\n~.");
    is_over(&mut d, &net);
}

#[test]
fn files_by_the_menu() {
    let data = some(5000);
    // XMODEM and Punter don't tell a name.
    for (kind, name, how, choice) in [("ansi", "XMODEM", Protocol::Xmodem1k, 2), ("petscii", "Punter", Protocol::Punter, 0), ("ansi", "ZMODEM", Protocol::Zmodem, 0)] {
        let (mut d, net) = desk();
        d.world.put("/home/mine.prg", Kind::File, &data);
        d.shell.text(&format!("telnet -t {kind} 198.51.100.7\n"));
        turns(&mut d, 100);
        let choose = |d: &mut Desk, n: usize| {
            (0..n).for_each(|_| key(d, &[], 0x4F));
            key(d, &[], ENTER);
        };
        if name != "ZMODEM" {
            key(&mut d, &[], F9);
            choose(&mut d, 1);
            choose(&mut d, 0);
            assert!(d.last().contains(&format!("<{name}>")), "{}", d.last());
            choose(&mut d, choice);
            d.shell.text("yours.prg\n");
            turns(&mut d, 60);
            carry(&mut d, &net, Transfer::send(how, vec![File { name: vec![], size: Some(5000), kind: None }], 0), &data);
            assert_eq!(d.world.nodes["/home/yours.prg"].data[..5000], data, "{name}");
        }
        key(&mut d, &[], F9);
        choose(&mut d, 1);
        choose(&mut d, 1);
        choose(&mut d, choice);
        // One that isn't there is asked for again.
        d.shell.text("nothing\n");
        turns(&mut d, 60);
        assert!(d.last().contains("nothing"), "{}", d.last());
        d.shell.text("mine.prg\n");
        turns(&mut d, 60);
        let got = carry(&mut d, &net, Transfer::receive(how, 0), &[]);
        assert_eq!(got[..5000], data, "{name}");
        assert!(status(&d).starts_with("mine.prg is there"), "{}", status(&d));
        d.shell.text("\n~.");
        is_over(&mut d, &net);
    }
}

#[test]
fn it_fits_into_the_terminal_of_a_pc() {
    let (mut d, net) = desk();
    let size = |d: &Desk| (screen(d).columns, screen(d).rows);
    d.shell.set_terminal(Some((70, 24)));
    d.shell.text("ssh me@198.51.100.7\n");
    turns(&mut d, 200);
    let Some(Way::Ssh { size: told, .. }) = net.0.borrow().way.clone() else { panic!() };
    assert_eq!((told, size(&d)), ((70, 23), (70, 23)));
    // It grows, and whoever had it leaves.
    for (terminal, wants) in [(Some((200, 60)), (80, 25)), (Some((10, 3)), (20, 5)), (None, (80, 25))] {
        d.shell.set_terminal(terminal);
        turns(&mut d, 200);
        assert_eq!((size(&d), net.0.borrow().size), ((wants.0.into(), wants.1.into()), Some(wants)));
    }
    d.shell.text("~.");
    is_over(&mut d, &net);
    // What a BBS sends is made for 25 lines.
    d.shell.set_terminal(Some((70, 24)));
    d.shell.text("telnet 198.51.100.7\n");
    turns(&mut d, 200);
    assert_eq!(size(&d), (80, 25));
    d.shell.text("~.");
    is_over(&mut d, &net);
}

#[test]
fn ssh() {
    let (mut d, net) = desk();
    let ask = |changed| Stage::Asks(Ask::Host { fingerprint: "SHA256:abc".into(), changed });
    net.stage(ask(false));
    net.0.borrow_mut().then = [Stage::Asks(Ask::Password), Stage::Asks(Ask::Password), Stage::Open(None)].into();
    d.run("ssh -p 2222 me@198.51.100.7");
    assert!(d.last().contains("isn't known yet. Its key is SHA256:abc") && d.last().ends_with("<Yes> <No>"), "{}", d.last());
    let Some(Way::Ssh { to, host, user, command, term, size }) = net.0.borrow().way.clone() else { panic!() };
    assert_eq!((to.port(), &*host, &*user, command, &*term, size), (2222, "198.51.100.7", "me", None, "xterm-256color", (80, 25)));
    d.press(ENTER);
    for word in ["wrong", "secret"] {
        assert!(d.last().ends_with("Password for me@198.51.100.7:"), "{}", d.last());
        d.shell.text(word);
        assert_eq!(d.shell.transcript().typing, "*".repeat(word.len()));
        d.shell.text("\n");
        turns(&mut d, 100);
    }
    assert_eq!(net.0.borrow().replies, [Reply::Yes, Reply::Word("wrong".into()), Reply::Word("secret".into())]);
    net.say("\x1B[38;5;200mGrüße\x1B[?1h".as_bytes());
    turns(&mut d, 60);
    assert!(!common::whole(d.shell.transcript(), 80).contains("secret"));
    let s = screen(&d);
    assert_eq!((s.text(0), s.colour(s.cells[0].ink)), ("Grüße".into(), 0xFF00D7));
    key(&mut d, &[], 0x52);
    d.shell.text("ü");
    turns(&mut d, 40);
    assert_eq!(net.heard(), "\x1BOAü".as_bytes());
    net.stage(Stage::Ended(Some(0)));
    is_over(&mut d, &net);
    // Another key: No, and it ends there.
    net.stage(ask(true));
    net.0.borrow_mut().then = [Stage::Failed(Fault::Other("no".into()))].into();
    d.run("ssh me@198.51.100.7");
    assert!(d.last().contains("CAREFUL"), "{}", d.last());
    d.press(ENTER);
    assert!(d.last().ends_with("not gone there"), "{}", d.last());
    is_over(&mut d, &net);
    // Escape at a question is enough, too.
    net.stage(ask(false));
    d.run("ssh me@198.51.100.7");
    d.press(0x29);
    is_over(&mut d, &net);
}

#[test]
fn a_command_there() {
    let (mut d, net) = desk();
    net.say(b"one\ntwo\n");
    net.stage(Stage::Ended(Some(3)));
    assert_eq!(d.run("ssh me@198.51.100.7 ls -l /tmp | grep two"), "two");
    let Some(Way::Ssh { command, .. }) = net.0.borrow().way.clone() else { panic!() };
    assert_eq!(command.as_deref(), Some("ls -l /tmp"));
    net.say(b"x\n");
    assert_eq!(d.run("ssh me@198.51.100.7 false || echo $?"), "x\n3");
    net.stage(Stage::Open(None));
    d.shell.text("cat notes.txt | ssh me@198.51.100.7 wc\n");
    turns(&mut d, 400);
    assert_eq!(net.heard(), "one\ntwo words\nthree\nfour\nfünf".as_bytes());
    net.stage(Stage::Ended(Some(0)));
    is_over(&mut d, &net);
    // From elsewhere nobody can be asked.
    net.stage(Stage::Asks(Ask::Password));
    net.0.borrow_mut().then = [Stage::Failed(Fault::Other("no".into()))].into();
    assert!(d.shell.exec("ssh me@198.51.100.7 ls"));
    d.settle();
    assert_eq!(net.0.borrow().replies, [Reply::No]);
    assert!(d.shell.exec("telnet 198.51.100.7"));
    d.settle();
    assert!(d.last().contains("somebody in front of it"), "{}", d.last());
    is_over(&mut d, &net);
}

#[test]
fn apps_get_rights_by_a_word() {
    let mut d = Desk::new(Fake::new(), "/", 60);
    assert_eq!(d.run("allow"), "No app wants the internet or your files.");
    let wants = |app: &str, uses: &[Use], is_other| Wants { app: app.into(), uses: uses.into(), is_other };
    d.world.door.passes.apps = vec![wants("weather", &[Use::Internet], false), wants("notes", &Use::ALL, true)];
    assert_eq!(d.run("allow"), "weather   internet  it asks the first time\nnotes     internet  it asks the first time\nnotes     files     it asks the first time");
    assert!(d.run("allow set Weather yes").starts_with("weather   internet  yes\n") && d.world.door.passes.changed);
    assert!(d.run("allow set notes files yes").contains("start it, then it asks"));
    d.world.door.passes.enter(&Caller { app: "notes".into(), title: "Notes".into(), by: Some(Author { name: "A".into(), sum: [7; 32] }) });
    assert!(d.run("allow set notes files yes").ends_with("notes     internet  it asks the first time\nnotes     files     yes"));
    assert!(d.run("allow set notes no").ends_with("notes     internet  no\nnotes     files     no"));
    assert!(d.run("allow set weather ask").starts_with("weather   internet  it asks"));
    for (line, why) in [("gal yes", "no app or program gal that wants to do anything"), ("weather files yes", "no app or program weather that wants to do this"), ("weather perhaps", "set app ["), ("weather wings yes", "set app ["), ("weather", "set app [")] {
        assert!(d.run(&format!("allow set {line}")).contains(why), "{line}");
    }
    assert_eq!((d.run("allow list"), d.run("allow weather no")), (d.run("allow"), "allow: that is now allow set APP internet yes".into()));
    // A game whose modem has dialled is there as soon as somebody has said something.
    d.world.door.passes.read("c64/term yes\n");
    assert!(d.run("allow set C64/term no").ends_with("\nc64/term  internet  no"));
    assert!(!d.run("allow set c64/term ask").contains("c64"));
}

#[test]
fn hosts_and_the_own_key() {
    let (mut d, _) = desk();
    assert_eq!(d.run("ssh hosts"), "No other computer is known yet.");
    d.world.door.hosts.push(Host { name: "far.example".into(), key: [1; 32], print: "SHA256:abc".into() });
    assert_eq!(d.run("ssh hosts"), "far.example  SHA256:abc");
    assert!(d.run("ssh forget near.example").contains("isn't known"));
    assert_eq!(d.run("ssh forget far.example"), "far.example is asked for its key again.");
    assert!(d.world.door.hosts.is_empty() && d.world.door.hosts_changed);
    d.shell.text("ssh key\n");
    turns(&mut d, 20);
    assert!(d.world.door.wants_login);
    d.world.door.login = Some("ssh-ed25519 AAAA beam".into());
    d.settle();
    assert_eq!(d.last(), "ssh-ed25519 AAAA beam");
}

#[test]
fn a_list_to_dial() {
    let (mut d, net) = desk();
    assert_eq!(d.run("dial"), "Nobody is in the list yet.\n<Add> <Change the list>");
    // Asked for one after the other.
    d.run("dial add");
    d.shell.text("The Hub\n");
    d.settle();
    assert!(d.last().ends_with("<PC> <C64> <Amiga> <SSH>"), "{}", d.last());
    d.shell.text("c");
    d.settle();
    d.shell.text("198.51.100.7 6400\n");
    d.settle();
    assert!(d.last().ends_with("The Hub is in the list: telnet -t petscii 198.51.100.7 6400"), "{}", d.last());
    d.run("dial add 'The Pit' ssh -p 2222 me@198.51.100.7");
    let text = |d: &Desk| String::from_utf8(d.world.nodes["/home/dial.txt"].data.clone()).unwrap();
    assert!(text(&d).starts_with("# Who") && text(&d).ends_with("\nThe Hub: telnet -t petscii 198.51.100.7 6400\nThe Pit: ssh -p 2222 me@198.51.100.7\n"), "{}", text(&d));
    for (line, says) in [
        ("dial add 'the hub' telnet x", "in the list already"), ("dial add A rm -r /", "telnet or ssh"), ("dial add A telnet", "which computer"), ("dial add A:B telnet x", "can't be a name"),
        ("dial add A telnet x 0", "port is a number"), ("dial the", "2 begin with"), ("dial nobody", "isn't in the list"), ("dial remove The", "isn't in the list"),
    ] {
        let before = text(&d);
        assert!(d.run(line).contains(says) && text(&d) == before, "{line}: {}", d.last());
    }
    assert_eq!(d.run("dial | grep Pit"), "The Pit: ssh -p 2222 me@198.51.100.7");
    // From the list with a remote: up to it, and OK.
    d.run("dial");
    for button in [Button::Up, Button::Up, Button::Up, Button::Ok] {
        d.shell.button(button, true);
        d.shell.button(button, false);
        turns(&mut d, 20);
    }
    turns(&mut d, 100);
    assert_eq!((net.0.borrow().way.clone(), screen(&d).letters), (Some(Way::Tcp(SocketAddrV4::new(*TO.ip(), 6400))), Letters::Petscii), "{}", d.last());
    d.shell.text("~.");
    is_over(&mut d, &net);
    // From the menu: ready for OK, unless a line is being typed, which stays. What has the keys keeps them.
    for (typed, focus) in [("", Some("The Hub")), ("ec", None)] {
        d.shell.text(typed);
        assert!(d.shell.run("dial"));
        d.settle();
        assert_eq!((d.focus().as_deref(), d.shell.transcript().typing.as_str()), (focus, typed), "{}", d.last());
        d.shell.press_key(Key::Escape, false, false, false);
    }
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    d.shell.text("dial the p\n");
    turns(&mut d, 100);
    assert!(d.shell.is_calling() && !d.shell.run("dial"));
    d.shell.text("~.");
    is_over(&mut d, &net);
    // By the beginning of its name; what somebody wrote into the list is only run if it is a call.
    d.run("dial the p");
    assert!(matches!(&net.0.borrow().way, Some(Way::Ssh { to, .. }) if to.port() == 2222));
    d.shell.text("~.");
    is_over(&mut d, &net);
    d.world.put("/home/dial.txt", Kind::File, b"# mine\nBad: rm -r /home\r\nnonsense\n Good :telnet 198.51.100.7");
    assert!(d.run("dial bad").contains("telnet or ssh") && d.world.has("/home/notes.txt"));
    assert_eq!(d.run("dial remove GOOD"), "GOOD is out of the list");
    assert_eq!(text(&d), "# mine\nBad: rm -r /home\nnonsense\n");
}

/// Whoever is busy is called again, if somebody wants that, and only from the list.
#[test]
fn until_somebody_picks_up() {
    let (mut d, net) = desk();
    let busy = Stage::Failed(Fault::Other("refused".into()));
    net.stage(busy.clone());
    d.world.put("/home/dial.txt", Kind::File, b"Hub: telnet 198.51.100.7");
    let said = d.run("telnet 198.51.100.7");
    assert!(said.contains("refused") && !said.contains("again"), "{said}");
    let asked = d.run("dial hub");
    assert!(asked.contains("Call again until somebody picks up?"), "{asked}");
    assert_eq!(d.focus().as_deref(), Some("Call again"));
    d.press(0x4f);
    d.press(0x28);
    d.settle();
    assert!(d.last().contains("refused") && !net.0.borrow().open, "{}", d.last());
    d.run("dial hub");
    net.0.borrow_mut().way = None;
    d.press(0x28);
    for _ in 0..100_000 {
        d.turn();
        if net.0.borrow().way.is_some() && !net.0.borrow().open {
            // It rang once more, for nothing. The next time somebody is there.
            net.stage(Stage::Open(Some(TO)));
        }
        if d.shell.is_calling() {
            break;
        }
    }
    net.say(b"Welcome");
    turns(&mut d, 100);
    assert!(d.shell.is_calling() && net.0.borrow().open, "{}", d.last());
    d.shell.text("~.");
    is_over(&mut d, &net);
}

#[test]
fn until_an_ssh_picks_up() {
    let (mut d, net) = desk();
    d.world.put("/home/dial.txt", Kind::File, b"Box: ssh me@198.51.100.7");
    // It is there and doesn't want us: once is enough.
    net.stage(Stage::Failed(Fault::Other("wrong password".into())));
    assert!(d.run("dial box").ends_with("ssh: 198.51.100.7: wrong password"), "{}", d.last());
    net.stage(Stage::Failed(Fault::Other("no answer".into())));
    let said = d.run("ssh me@198.51.100.7");
    assert!(said.contains("no answer") && !said.contains("again"), "{said}");
    assert!(d.run("dial box").contains("no answer. Call again until somebody picks up?"), "{}", d.last());
    d.press(0x28);
    turns(&mut d, 12_000);
    assert!(d.last().contains(", 2 times now") && !d.shell.is_calling(), "{}", d.last());
    net.stage(Stage::Open(None));
    turns(&mut d, 12_000);
    assert!(d.shell.is_calling(), "{}", d.last());
    d.shell.text("~.");
    is_over(&mut d, &net);
}

/// Stopped at any moment nothing stays open.
#[test]
fn stopped() {
    let (mut d, net) = desk();
    for turn in [1, 2, 3, 5, 8, 20] {
        net.stage(Stage::Opening);
        d.shell.text("telnet 198.51.100.7\n");
        turns(&mut d, turn);
        key(&mut d, &[CTRL], 6);
        is_over(&mut d, &net);
    }
}

fn modem_sound(d: &mut Desk, value: i32) {
    d.world.values.insert("modem-sound", Setting { value, min: 0, max: 2, words: &["off", "on", "all"] });
}

/// Turns of a millisecond until the terminal is open or nothing is at work any more.
fn waits(d: &mut Desk) -> usize {
    for n in 0..60_000 {
        d.turn();
        let opened = d.shell.transcript().blocks.iter().rev().any(|b| b.parts.iter().any(|p| matches!(p, Part::Cells(c) if c.open)));
        if opened || !d.shell.is_busy() {
            return n;
        }
    }
    panic!("it takes too long: {}", d.last());
}

#[test]
fn a_call_is_heard() {
    let (mut d, net) = desk();
    modem_sound(&mut d, 1);
    net.say(b"\xFF\xFD\x18Welcome");
    d.shell.text("telnet 198.51.100.7\n");
    turns(&mut d, 1000);
    // Somebody is there at once and has an answer, but the modems still talk.
    assert!(net.heard() == b"\xFF\xFB\x18" && d.world.voice.is_some() && d.shell.is_calling());
    assert!((5000..14_000).contains(&waits(&mut d)));
    assert_eq!(screen(&d).text(0), "Welcome");
    turns(&mut d, 60);
    assert!(d.world.voice.is_none());
    // From now on the keys are for the other side.
    key(&mut d, &[], 0x04);
    assert_eq!(net.heard(), b"a");
    key(&mut d, &[], ENTER);
    d.shell.text("~.");
    is_over(&mut d, &net);

    // A key ends it, and does nothing else. So does a button.
    for button in [false, true] {
        net.say(b"Welcome");
        d.shell.text("telnet 198.51.100.7\n");
        turns(&mut d, 1000);
        net.heard();
        if button { d.shell.button(Button::Ok, true) } else { d.press(0x2c) }
        assert!(waits(&mut d) < 100);
        turns(&mut d, 60);
        assert_eq!((net.heard(), d.world.voice.is_some()), (vec![], false));
        d.shell.text("~.");
        is_over(&mut d, &net);
    }

    // Ctrl+C ends all of it, also before somebody is there.
    net.stage(Stage::Opening);
    d.shell.text("telnet 198.51.100.7\n");
    turns(&mut d, 3000);
    assert!(d.world.voice.is_some());
    d.shell.press_key(Key::Ctrl('c'), false, true, false);
    turns(&mut d, 60);
    assert!(d.world.voice.is_none() && !d.shell.is_busy() && !net.0.borrow().open);

    // Busy: the words come with the tone, which goes on, and any key ends it and counts.
    net.stage(Stage::Failed(Fault::Other("refused".into())));
    d.world.sounds.clear();
    d.shell.text("telnet 198.51.100.7\n");
    assert!(waits(&mut d) > 1000);
    assert!(d.last().contains("refused") && d.world.voice.is_some() && d.world.sounds.is_empty());
    turns(&mut d, 500);
    assert!(d.world.voice.is_some());
    d.shell.text("echo x\n");
    turns(&mut d, 60);
    assert!(d.last() == "x" && d.world.voice.is_none(), "{}", d.last());
}

#[test]
fn who_isnt_to_hear_a_call() {
    let (mut d, net) = desk();
    modem_sound(&mut d, 1);
    d.shell.text("ssh me@198.51.100.7\n");
    assert!(waits(&mut d) < 300 && d.world.voice.is_none());
    d.shell.text("~.");
    is_over(&mut d, &net);
    // Somebody elsewhere has no use for it.
    for c in "telnet 198.51.100.7".chars() {
        d.shell.press_key(Key::Char(c), false, false, false);
    }
    d.shell.press_key(Key::Enter, false, false, false);
    assert!(waits(&mut d) < 300 && d.world.voice.is_none());
    d.shell.text("~.");
    is_over(&mut d, &net);
    // With `all` it is heard with ssh, too, but not with a command there.
    modem_sound(&mut d, 2);
    net.stage(Stage::Asks(Ask::Password));
    net.0.borrow_mut().then = [Stage::Open(Some(TO))].into();
    d.shell.text("ssh me@198.51.100.7\n");
    turns(&mut d, 1000);
    assert!(d.world.voice.is_some() && !d.last().contains("Password"));
    turns(&mut d, 14_000);
    assert!(d.world.voice.is_none() && d.last().contains("Password"), "{}", d.last());
    d.shell.text("x\n");
    assert!(waits(&mut d) < 300);
    d.shell.text("~.");
    is_over(&mut d, &net);
}

#[test]
fn as_slow_as_it_was() {
    let (mut d, net) = desk();
    assert!(d.run("telnet -b 200 198.51.100.7").contains("300 to 115200"));
    (0..30).for_each(|_| net.say(&[b'x'; 40]));
    d.shell.text("telnet -b 300 198.51.100.7\n");
    waits(&mut d);
    let count = |d: &Desk| screen(d).cells.iter().filter(|c| c.letter == 'x').count();
    let before = count(&d);
    turns(&mut d, 10_000);
    let now = count(&d) - before;
    assert!((298..=302).contains(&now), "{now}");
    // It hangs up only when all is through.
    net.stage(Stage::Ended(None));
    turns(&mut d, 20_000);
    assert!(d.shell.is_calling());
    turns(&mut d, 12_000);
    assert_eq!(count(&d), 1200);
    is_over(&mut d, &net);
}
