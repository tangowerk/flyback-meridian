//! A computer at the serial port and a network that the test plays.

use luneo_beam_modem::{Course, Event, Fail, Lines, Modem, SPEEDS};

const HZ: u32 = 1_000_000;

struct Rig {
    m: Modem,
    now: u64,
}

impl Rig {
    fn new(port: u32) -> Self {
        Self { m: Modem::new(HZ, port), now: 5_000_000 }
    }

    /// Types it, a letter each time the port has sent one; what the modem says to it.
    fn say(&mut self, text: &str) -> String {
        for b in text.bytes() {
            self.now += 10 * HZ as u64 / self.m.port() as u64;
            self.m.put(b, self.now);
        }
        self.hear(20_000)
    }

    /// What it says within so many microseconds.
    fn hear(&mut self, long: u64) -> String {
        let (end, mut all) = (self.now + long, vec![]);
        loop {
            while let Some(b) = self.m.take(self.now) {
                all.push(b);
            }
            let next = self.m.next();
            if next > end {
                break;
            }
            self.now = self.now.max(next);
            self.m.poll(self.now);
        }
        self.now = end;
        String::from_utf8_lossy(&all).into_owned()
    }

    fn online(port: u32) -> Self {
        let mut r = Self::new(port);
        r.say("ATE0\r");
        r.say("ATDT bbs.example\r");
        assert_eq!(r.m.events(), [Event::Dial("bbs.example".into())]);
        r.m.connected(Ok(()), r.now);
        assert!(r.hear(1).contains("CONNECT"));
        r
    }
}

#[test]
fn commands_and_what_it_says_to_them() {
    for (line, says) in [
        ("AT\r", "\r\nOK\r\n"), ("at\r", "\r\nOK\r\n"), ("  AT E0 V1 Q0\r", "\r\nOK\r\n"), ("ATV0\r", "0\r"), ("ATQ1\r", ""), ("ATE0V0X4&C1&D2S0=0\r", "0\r"),
        ("ATS7?\r", "\r\n050\r\nOK\r\n"), ("ATS7=33S7?\r", "\r\n033\r\nOK\r\n"), ("ATS200?\r", "\r\n000\r\nOK\r\n"), ("ATS=\r", "\r\nOK\r\n"), ("ATS7=256\r", "\r\nERROR\r\n"), ("ATS256=1\r", "\r\nERROR\r\n"),
        ("AT&F&C1&D2X4W2\\N3%C1&K3\r", "\r\nOK\r\n"), ("ATZ\r", "\r\nOK\r\n"), ("ATE2\r", "\r\nERROR\r\n"), ("AT!\r", "\r\nERROR\r\n"), ("AT&\r", "\r\nERROR\r\n"), ("AT\\\r", "\r\nERROR\r\n"), ("AT+MS=V34\r", "\r\nERROR\r\n"),
        ("ATA\r", "\r\nNO CARRIER\r\n"), ("ATO\r", "\r\nERROR\r\n"), ("ATH\r", "\r\nOK\r\n"), ("ATD\r", "\r\nERROR\r\n"), ("ATDT\r", "\r\nERROR\r\n"), ("ATDL\r", "\r\nERROR\r\n"),
        ("ATM0L3&N3\r", "\r\nOK\r\n"), ("AT&N99\r", "\r\nERROR\r\n"), ("ATNET0I3\r", "\r\n2400 BIT/S AT THE PORT, TELNET OFF\r\nOK\r\n"), ("hello\r", ""), ("\r\r\n", ""), ("ATX\x08E1\r", "\r\nOK\r\n"), ("ATS99999999999=1\r", "\r\nERROR\r\n"),
    ] {
        let mut r = Rig::new(2400);
        r.say("ATE0\r");
        assert_eq!(r.say(line), says, "{line:?}");
        assert!(r.m.events().is_empty(), "{line:?}");
    }
    // Longer than any command, and the next one is good again.
    let mut r = Rig::new(2400);
    r.say("ATE0\r");
    assert_eq!(r.say(&format!("AT{}\r", "E0".repeat(200))), "\r\nERROR\r\n");
    assert_eq!((r.say("AT\r"), r.say("ATV0\r"), r.say("A/")), ("\r\nOK\r\n".into(), "0\r".into(), "0\r".into()));
    // Its echo, and letters of a C64.
    let mut r = Rig::new(2400);
    assert_eq!(r.say("ATI\r"), "ATI\r\r\nBEAM MODEM\r\nOK\r\n");
    [0xC1, 0xD4, 0xC5, b'0', 13].iter().for_each(|b| r.m.put(*b, r.now));
    r.hear(1);
    assert_eq!(r.say("AT\r"), "\r\nOK\r\n");
}

#[test]
fn a_call_from_beginning_to_end() {
    let mut r = Rig::online(2400);
    assert_eq!(r.m.lines(), Lines { carrier: true, ready: true, clear: true });
    r.m.receive(b"Welcome", r.now);
    assert_eq!(r.hear(100_000), "Welcome");
    r.say("hi\r");
    assert_eq!(r.m.events(), [Event::Data(b"hi\r".to_vec())]);
    // Without a pause before or behind it +++ is only text.
    r.say("+++");
    assert_eq!(r.hear(3_000_000), "");
    r.say("a+++b");
    r.hear(2_000_000);
    assert_eq!(r.say("++"), "");
    r.hear(2_000_000);
    r.say("++++");
    assert_eq!(r.hear(3_000_000), "");
    r.m.events();
    r.say("+++");
    assert_eq!(r.hear(1_100_000), "\r\nOK\r\n");
    // What comes meanwhile isn't lost.
    r.m.receive(b"more", r.now);
    assert_eq!((r.say("AT\r"), r.m.carrier()), ("\r\nOK\r\n".into(), true));
    assert_eq!(r.say("ATDT other.example\r"), "\r\nERROR\r\n");
    assert_eq!(r.say("ATO\r"), "\r\nCONNECT 2400\r\nmore");
    r.m.events();
    r.hear(1_100_000);
    r.say("+++");
    r.hear(1_100_000);
    assert_eq!(r.say("ATHDT next.example\r"), "");
    assert_eq!(r.m.events(), [Event::Data(b"+++".to_vec()), Event::Hangup, Event::Dial("next.example".into())]);
    r.m.connected(Err(Fail::Busy), r.now);
    assert_eq!((r.hear(1), r.m.lines().carrier), ("\r\nBUSY\r\n".into(), false));
}

#[test]
fn what_the_other_side_said_last_is_still_told() {
    let mut r = Rig::online(300);
    r.m.receive(b"goodbye", r.now);
    r.m.carrier_lost(r.now);
    assert_eq!(r.hear(500_000), "goodbye\r\nNO CARRIER\r\n");
    assert!(r.m.events().is_empty() && !r.m.carrier());
    r.m.receive(b"late", r.now);
    assert_eq!(r.hear(500_000), "");
}

#[test]
fn what_is_told_of_a_call() {
    for (set, fail, says) in [
        ("X4", Fail::Busy, "\r\nBUSY\r\n"), ("X4", Fail::NoAnswer, "\r\nNO ANSWER\r\n"), ("X4", Fail::Wrong, "\r\nNO CARRIER\r\n"), ("X4", Fail::NoCarrier, "\r\nNO CARRIER\r\n"), ("X1", Fail::Busy, "\r\nNO CARRIER\r\n"),
        ("V0", Fail::Busy, "7\r"), ("Q1", Fail::Busy, ""),
    ] {
        let mut r = Rig::new(9600);
        r.say(&format!("ATE0{set}\r"));
        r.say("ATDP5550199\r\n");
        assert_eq!(r.m.events(), [Event::Dial("5550199".into())]);
        r.m.connected(Err(fail), r.now);
        assert_eq!(r.hear(1), says, "{set} {fail:?}");
        // The same once more.
        r.say("ATDL\r");
        assert_eq!(r.m.events(), [Event::Dial("5550199".into())]);
    }
    for (port, set, says) in [(300, "", "CONNECT"), (1200, "", "CONNECT 1200"), (38_400, "", "CONNECT 38400"), (38_400, "X0", "CONNECT"), (115_200, "S37=6", "CONNECT 2400"), (115_200, "&N16", "CONNECT 33600"), (1200, "&N16", "CONNECT 1200")] {
        let mut r = Rig::new(port);
        r.say(&format!("ATE0{set}\r"));
        r.say("ATDTa.example\r");
        r.m.connected(Ok(()), r.now);
        assert_eq!(r.hear(1), format!("\r\n{says}\r\n"), "{port} {set}");
    }
}

#[test]
fn giving_up() {
    let mut r = Rig::new(1200);
    r.say("ATE0DTa.example\r");
    r.m.events();
    assert_eq!(r.say(" "), "\r\nNO CARRIER\r\n");
    assert_eq!(r.m.events(), [Event::Hangup]);
    // The network was quicker than it heard of that.
    r.m.connected(Ok(()), r.now);
    assert_eq!((r.m.events(), r.m.carrier()), (vec![Event::Hangup], false));
    // Before anybody knew of the call.
    r.say("ATDTa.example\r ");
    assert!(r.m.events().is_empty());
}

#[test]
fn without_dtr() {
    for (set, is_on, says) in [("&D0", true, ""), ("&D1", true, "\r\nOK\r\n"), ("&D2", false, ""), ("&D3", false, "")] {
        let mut r = Rig::new(2400);
        r.say(&format!("ATE0{set}\r"));
        r.say("ATDTa.example\r");
        r.m.connected(Ok(()), r.now);
        r.hear(1);
        r.m.events();
        // A program that opens the port lets it go for a moment.
        r.m.set_dtr(false, r.now);
        r.hear(20_000);
        r.m.set_dtr(true, r.now);
        r.hear(1_000_000);
        assert!(r.m.carrier());
        r.m.set_dtr(false, r.now);
        assert_eq!(r.hear(1_000_000), says, "{set}");
        assert_eq!((r.m.carrier(), r.m.events()), (is_on, if is_on { vec![] } else { vec![Event::Hangup] }), "{set}");
    }
}

#[test]
fn the_line_paces_the_bytes_both_ways() {
    for speed in SPEEDS {
        let mut r = Rig::new(115_200);
        r.m.set_line(speed, false);
        r.say("ATE0\r");
        r.say("ATDTa.example\r");
        r.m.connected(Ok(()), r.now);
        r.hear(1);
        r.m.receive(&vec![b'x'; 12_000], r.now);
        let came = r.hear(1_000_000).len() as u32;
        assert!(came.abs_diff(speed / 10) <= 2 + speed / 1000, "{speed}: {came}");
        // More than it takes: it says so, and loses nothing of what came before that.
        r.m.events();
        let mut put = 0;
        while r.m.lines().clear && put < 5000 {
            r.now += 86;
            r.m.put(b'y', r.now);
            put += 1;
        }
        let (mut left, from) = (0, r.now);
        while left < put && r.now < from + 60_000_000 {
            r.hear(100_000);
            left += r.m.events().iter().map(|e| if let Event::Data(d) = e { d.len() } else { 0 }).sum::<usize>();
        }
        assert_eq!(left, put, "{speed}");
    }
}

#[test]
fn a_call_takes_as_long_as_it_sounds() {
    let mut r = Rig::new(2400);
    r.m.set_line(0, true);
    r.say("ATE0DT555-0199\r");
    let began = r.now;
    r.hear(200_000);
    assert!(r.m.sounding(r.now).is_some());
    r.m.connected(Ok(()), r.now);
    r.m.receive(b"Hello", r.now);
    assert_eq!(r.hear(3_000_000), "");
    assert!(!r.m.carrier() && r.m.is_dialing());
    assert_eq!(r.hear(6_000_000), "\r\nCONNECT 2400\r\nHello");
    assert!(r.m.sounding(r.now).is_none() && r.now > began);
    // A busy tone is still heard when the modem has said it.
    let mut r = Rig::new(2400);
    r.m.set_line(0, true);
    r.say("ATE0DT5\r");
    r.m.connected(Err(Fail::Busy), r.now);
    let mut said = String::new();
    while said.is_empty() {
        said = r.hear(10_000);
    }
    assert_eq!(said, "\r\nBUSY\r\n");
    assert!(r.m.sounding(r.now).is_some());
    r.hear(5_000_000);
    assert!(r.m.sounding(r.now).is_none());
    // M0 is quick and silent, M2 goes on.
    let mut r = Rig::new(2400);
    r.m.set_line(0, true);
    r.say("ATE0M0DT5\r");
    assert!(r.m.sounding(r.now).is_none());
    r.m.connected(Ok(()), r.now);
    assert!(r.hear(1).contains("CONNECT"));
    let mut r = Rig::new(2400);
    r.m.set_line(0, true);
    r.say("ATM2L1DT5\r");
    r.m.connected(Ok(()), r.now);
    r.hear(20_000_000);
    assert_eq!(r.m.sounding(r.now).map(|s| s.heard), Some(Course::data(2400)));
}

/// Whatever is typed and whatever the network says: it goes on, and a state in between makes no difference.
#[test]
fn anything_at_all() {
    let mut x = 0x1234_5678_u32;
    let mut dice = move |n: u32| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x % n
    };
    let bits = ["AT", "D", "T", "P", "H", "O", "+", "+++", "S", "=", "?", "&", "\\", "0", "9999999999", "Z", "&F", "E", "V", "NET", "L", "\r", "\r", "\r\n", "\x08", "a.example:23", " ", "\u{fe}", "A/", "M2", "S3=0", "S2=200", "Q", "S12=0"];
    for round in 0..300 {
        let mut a = Rig::new(SPEEDS[dice(12) as usize]);
        a.m.set_line(SPEEDS[dice(12) as usize], dice(2) == 0);
        for _ in 0..200 {
            match dice(12) {
                0 => a.m.connected(if dice(3) > 0 { Ok(()) } else { Err(Fail::Wrong) }, a.now),
                1 => a.m.receive(&vec![dice(256) as u8; dice(3000) as usize], a.now),
                2 => a.m.carrier_lost(a.now),
                3 => a.m.set_dtr(dice(2) == 0, a.now),
                4 => a.m.set_port(dice(200_000)),
                5 => drop(a.m.events()),
                6 => a.now += dice(5_000_000) as u64,
                7 if dice(5) == 0 => a.m.forget_call(a.now),
                _ => {
                    let text = bits[dice(bits.len() as u32) as usize];
                    text.bytes().for_each(|b| a.m.put(b, a.now));
                }
            }
            let kept = a.m.save();
            let mut b = Rig::new(300);
            b.m.set_line(33_600, true);
            assert!(b.m.load(&kept), "{round}");
            assert_eq!(b.m.save(), kept);
            // Damaged ones are refused or harmless.
            let mut bad = kept.clone();
            let at = dice(bad.len() as u32) as usize;
            bad[at] ^= 1 << dice(8);
            b.m.load(&bad);
            assert!(!b.m.load(&kept[..at]));
            b.now = a.now;
            b.hear(100_000);
            assert!(a.hear(dice(100_000) as u64).len() < 100_000);
        }
    }
}
