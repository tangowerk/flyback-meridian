//! Lines as they are, for whoever writes them again: nothing is cut or changed, and it is known whether the last one had an end.

use crate::{
    streams::{Batch, Input},
    text,
    work::Res,
};
use alloc::{collections::VecDeque, format, string::String, vec::Vec};

/// Bytes of a line.
const LONGEST: usize = 64 << 10;

pub struct Texts {
    input: Input,
    rest: Vec<u8>,
    ready: VecDeque<String>,
    ended: bool,
    /// The last line of all goes on: it has no line feed.
    pub open: bool,
}

impl Texts {
    pub fn on(input: Input) -> Self {
        Self { input, rest: Vec::new(), ready: VecDeque::new(), ended: false, open: false }
    }

    async fn more(&mut self) -> Res<()> {
        while self.ready.is_empty() && !self.ended {
            match self.input.next().await? {
                Some(Batch::Bytes(bytes)) => {
                    for line in bytes.split_inclusive(|b| *b == b'\n') {
                        self.rest.extend(line);
                        if self.rest.len() > LONGEST {
                            return Err(format!("a line has more than {}", text::size(LONGEST as u64)));
                        }
                        if self.rest.last() == Some(&b'\n') {
                            self.rest.pop();
                            self.ready.push_back(text::decode(&self.rest));
                            self.rest.clear();
                        }
                    }
                }
                Some(Batch::Things(things)) => {
                    if !self.rest.is_empty() {
                        self.ready.push_back(text::decode(&core::mem::take(&mut self.rest)));
                    }
                    self.ready.extend(things.iter().map(|t| t.text()));
                }
                None => {
                    self.ended = true;
                    self.open = !self.rest.is_empty();
                    if self.open {
                        self.ready.push_back(text::decode(&core::mem::take(&mut self.rest)));
                    }
                }
            }
        }
        Ok(())
    }

    pub async fn next(&mut self) -> Res<Option<String>> {
        self.more().await?;
        Ok(self.ready.pop_front())
    }

    /// Whether the one that came last was the last one.
    pub async fn is_last(&mut self) -> Res<bool> {
        self.more().await?;
        Ok(self.ready.is_empty())
    }
}
