//! Wi-Fi: the made-up chip of crates/wifi starts, looks around and joins, while some of its frames are changed, and others come from nowhere.

use super::{Input, MB, pieces};
use crate::Target;
use crate::wifi_chip::{Chip, Line, NAME, PASSWORD};
use flyback_wifi::{Desk, Files, Known, News, Wish};
use std::{cell::RefCell, rc::Rc, task::{Context, Waker}};

pub const ALL: &[Target] = &[Target { name: "wifi", seeds, run, longest: 4096, memory: 8 * MB, cases: 150 }];

/// How, and then the changes: number of the frame, where in it, and with what. A place from 0x8000 on: a whole frame, whose first byte says of which kind.
fn seeds() -> Vec<Vec<u8>> {
    let change = |frame: u16, at: u16, with: &[u8]| [&frame.to_le_bytes()[..], &at.to_le_bytes(), &pieces(&[with])].concat();
    let record = [&[0x20, 0, 0, 0][..], &[0; 12], &[0x88, 0x6C, 0, 0, 0, 0, 0, 0, 0x10, 0x18, 0, 1, 0, 2, 0, 0, 0, 0, 0, 69, 0, 0, 0, 8], &[0; 12], &[0, 0, 0, 200], &[0; 24], &[255; 200]].concat();
    let whole = |kind: u8, body: &[u8]| [&[kind][..], body].concat();
    let mut all = vec![vec![0], vec![1]];
    // Lengths, the kind, where the data begin, the credit; then what is in it.
    for at in [0, 2, 5, 7, 9, 12, 15, 16, 20, 24, 28, 60, 110, 200] {
        all.push([&[0][..], &change(20, at, &[0xFF]), &change(22, at, &[1, 0, 0xFE, 0xFF])].concat());
        all.push([&[1][..], &change(3, at, &[0x80, 0, 9]), &change(25, at, &[0; 4])].concat());
    }
    all.push([&[0][..], &change(18, 0x8000, &whole(1, &record)), &change(21, 0x8000, &whole(2, &[0x20, 0, 0, 200, 1])), &change(23, 0x8000, &whole(0, &[7; 40]))].concat());
    all
}

fn run(data: &[u8]) {
    talk(data);
}

/// Whether it came into the network.
fn talk(data: &[u8]) -> bool {
    let mut input = Input(data);
    let how = input.byte();
    let mut changes = Vec::new();
    while !input.is_empty() && changes.len() < 64 {
        changes.push((u32::from(input.word()) % 64, input.word(), input.piece().to_vec()));
    }
    let chip = Chip::new();
    for (_, _, with) in changes.iter().filter(|c| c.1 >= 0x8000) {
        if let [kind, body @ ..] = &with[..] {
            chip.borrow_mut().more.push(Vec::from([&[*kind & 3][..], &body[..body.len().min(2030)]].concat()));
        }
    }
    let mut count = 0;
    chip.borrow_mut().spoils = Some(Box::new(move |frame| {
        count += 1;
        for (_, at, with) in changes.iter().filter(|c| c.0 == count && c.1 < 0x8000) {
            frame.iter_mut().skip((*at).into()).zip(with).for_each(|(to, b)| *to = *b);
        }
    }));
    let mut firmware = vec![3; 100_000];
    firmware[..4].fill(0xB8);
    let files = Files { firmware, board: b"boardtype=1\n".to_vec(), countries: vec![1; 1500] };
    let desk = Rc::<RefCell<Desk>>::default();
    let mut flow = flyback_wifi::run(Box::new(Line(chip.clone())), files, desk.clone());
    desk.borrow_mut().known = vec![Known { name: NAME.into(), password: PASSWORD.into() }];
    let mut was_in = false;
    let end = 40_000_000;
    while chip.borrow().now < end {
        chip.borrow_mut().now += 200;
        let is_over = flow.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_ready();
        let news = desk.borrow_mut().take_news();
        match news {
            Some(News::Ready(about)) => {
                assert!(about.version.len() <= 128 && about.version.bytes().all(|b| (b' '..=b'~').contains(&b)));
                if how & 1 != 0 {
                    desk.borrow_mut().wish = Some(Wish::Scan);
                }
            }
            Some(News::Joined(name)) => {
                was_in |= name == NAME;
                desk.borrow_mut().send(vec![9; 300]);
                chip.borrow_mut().network(&[7; 300]);
            }
            _ => {}
        }
        let mut desk = desk.borrow_mut();
        assert!(desk.found.len() <= 64 && desk.found.iter().all(|f| (1..=32).contains(&f.name.len()) && !f.name.chars().any(char::is_control)));
        while let Some(frame) = desk.take() {
            assert!((14..=1514).contains(&frame.len()));
        }
        if is_over || was_in && chip.borrow().frames.is_empty() && chip.borrow().now > end / 4 {
            break;
        }
    }
    was_in
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_examples_come_far() {
        let all = seeds();
        assert!(talk(&all[0]) && talk(&all[1]));
        assert!(all.iter().filter(|s| talk(s)).count() > all.len() / 2);
    }
}
