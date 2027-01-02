//! A file that an app has loaded and hands over: the kernel gives it to the shell, which asks a person, and hears at the end what has become of it.

use alloc::{rc::Rc, string::{String, ToString}};
use core::cell::RefCell;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Given {
    /// Where it is now.
    Kept { path: String, started: bool },
    /// In words: it is where it was.
    No(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gift {
    /// Of the app.
    pub title: String,
    pub path: String,
    /// Where the app says that it has it from. Nobody knows whether that is so.
    pub from: String,
    end: Rc<RefCell<Option<Given>>>,
}

/// For the one that waits for it.
#[derive(Debug)]
pub struct Waiting(Rc<RefCell<Option<Given>>>);

impl Gift {
    pub fn new(title: String, path: String, from: String) -> (Self, Waiting) {
        let end = Rc::default();
        (Self { title, path, from, end: Rc::clone(&end) }, Waiting(end))
    }

    /// The first word counts.
    pub fn end(&self, given: Given) {
        self.end.borrow_mut().get_or_insert(given);
    }

    /// Whether the app still waits. Nobody is asked any more once it has heard that nobody answers.
    pub fn is_awaited(&self) -> bool {
        Rc::strong_count(&self.end) > 1
    }
}

impl Waiting {
    /// Also when nobody has it any more: whatever was to ask for it is gone.
    pub fn poll(&self) -> Option<Given> {
        let given = self.0.borrow_mut().take();
        given.or_else(|| (Rc::strong_count(&self.0) == 1).then(|| Given::No("nobody has said yes to it".to_string())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_always_ends() {
        let new = || Gift::new("Flash".into(), "/a".into(), String::new());
        let (gift, waiting) = new();
        assert_eq!(waiting.poll(), None);
        let kept = Given::Kept { path: "/b".into(), started: true };
        gift.end(kept.clone());
        gift.end(Given::No("late".into()));
        assert_eq!(waiting.poll(), Some(kept));
        let (gift, waiting) = new();
        drop(gift);
        assert!(matches!(waiting.poll(), Some(Given::No(_))));
        let (gift, waiting) = new();
        assert!(gift.is_awaited());
        drop(waiting);
        assert!(!gift.is_awaited());
    }
}
