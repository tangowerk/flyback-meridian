//! A receiver at home: the made-up chip at one end, the desk of the main loop at the other.

#![allow(dead_code)]

use crate::chip::{self, Line, pad::Pad, typist::Typist};
use luneo_beam_bluetooth::{Desk, News, Wish, run};
use std::{cell::RefCell, pin::Pin, rc::Rc, task::{Context, Waker}};

pub const OURS: [u8; 6] = [2, 0x11, 0x22, 0x33, 0x44, 0x55];

pub struct House {
    pub line: Line,
    pub desk: Rc<RefCell<Desk>>,
    flow: Pin<Box<dyn Future<Output = ()>>>,
    /// What the log would have.
    pub log: Vec<String>,
}

impl House {
    pub fn with_pads(pads: Vec<Pad>) -> Self {
        Self::new(pads, Vec::new())
    }

    pub fn new(pads: Vec<Pad>, typists: Vec<Typist>) -> Self {
        let (line, desk) = (Line::default(), Rc::<RefCell<Desk>>::default());
        (line.0.borrow_mut().pads, line.0.borrow_mut().typists) = (pads, typists);
        let mut h = Self { flow: run(Box::new(line.clone()), chip::PATCH.to_vec(), OURS, desk.clone()), line, desk, log: Vec::new() };
        assert!(matches!(h.next(), News::Ready(_)));
        h
    }

    pub fn turn(&mut self) {
        self.line.0.borrow_mut().turn();
        assert!(self.flow.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
    }

    pub fn news(&mut self, turns: u32) -> Option<News> {
        (0..turns).find_map(|_| {
            self.turn();
            let news = self.desk.borrow_mut().take_news();
            if let Some(News::Step(text)) = news {
                self.log.push(text);
                return None;
            }
            news
        })
    }

    pub fn next(&mut self) -> News {
        self.news(200_000).expect("some news")
    }

    pub fn pair(&mut self) -> News {
        self.desk.borrow_mut().wish = Some(Wish::Look(1));
        (0..5000).for_each(|_| self.turn());
        assert!(!self.desk.borrow().found.is_empty());
        assert!(matches!(self.next(), News::Found));
        while let Some(news) = self.desk.borrow_mut().take_news() {
            assert!(matches!(news, News::Found));
        }
        self.desk.borrow_mut().wish = Some(Wish::Pair(0));
        self.next()
    }
}

