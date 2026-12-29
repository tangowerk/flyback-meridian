//! What the shell sees of the viewer: `/viewer/name`, `/viewer/zoom`. All of it are values of the picture that is looked at.

use alloc::{format, string::{String, ToString}, vec::Vec};
use core::task::Poll;

use luneo_beam_home::{Answer, Entry, Fault, Kind};

use super::look::{LEVELS, MODES};
use super::{LONGEST, Viewer};
use crate::inside::{Inside, entry};

/// In the order of the alphabet.
const VALUES: [&str; 7] = ["count", "height", "mode", "name", "slideshow", "width", "zoom"];

impl Viewer {
    fn text(&self, value: &str) -> String {
        let head = self.picture().map(|p| p.head);
        match value {
            "count" => self.folder.count().to_string(),
            "height" => head.map_or(0, |h| h.height).to_string(),
            "mode" => self.set.mode.map_or("auto", |m| MODES[m as usize]).to_string(),
            "name" => self.set.name.clone(),
            "slideshow" => if self.set.slides { self.set.seconds } else { 0 }.to_string(),
            "width" => head.map_or(0, |h| h.width).to_string(),
            _ => self.levels()[self.set.level as usize].to_string(),
        }
    }

    fn levels(&self) -> &'static [usize] {
        &LEVELS[self.picture().is_some_and(|p| p.art) as usize]
    }

    fn set_value(&mut self, value: &str, text: &str) -> Result<(), Fault> {
        let fault = |why: String| Err(Fault::Other(why));
        match value {
            "mode" => {
                let mode = MODES.iter().position(|m| m.eq_ignore_ascii_case(text)).map(|m| m as u8);
                if mode.is_none() && !text.eq_ignore_ascii_case("auto") {
                    return fault(format!("mode is auto or one of {}", MODES.join(", ")));
                }
                self.set_mode(mode);
            }
            "name" => {
                if !self.open(text) {
                    return fault("no such picture in this folder".to_string());
                }
            }
            "slideshow" => match text.parse::<u16>() {
                Ok(0) => self.slide_show(false),
                Ok(seconds) if seconds <= LONGEST => {
                    self.set.seconds = seconds;
                    self.slide_show(true);
                }
                _ => return fault(format!("slideshow takes seconds from 1 to {LONGEST}, or 0 to end it")),
            },
            "zoom" => match text.trim_end_matches('%').parse::<usize>().ok().filter(|z| (100..=800).contains(z)) {
                Some(percent) => {
                    // The next one that isn't more.
                    let level = self.levels().iter().rposition(|l| *l <= percent).unwrap_or(0);
                    self.zoom(level as u8);
                }
                None => return fault("zoom takes percent from 100 to 800".to_string()),
            },
            _ => return Err(Fault::ReadOnly),
        }
        Ok(())
    }
}

fn value(path: &str) -> Result<Option<&'static str>, Fault> {
    let path = path.trim_matches('/');
    let (first, rest) = path.split_once('/').unwrap_or((path, ""));
    match VALUES.iter().find(|v| v.eq_ignore_ascii_case(first)) {
        _ if path.is_empty() => Ok(None),
        Some(value) if rest.is_empty() => Ok(Some(value)),
        Some(_) => Err(Fault::NotAFolder),
        None => Err(Fault::NotFound),
    }
}

impl Inside for Viewer {
    fn list(&mut self, path: &str) -> Answer<Vec<Entry>> {
        Poll::Ready(match value(path)? {
            None => Ok(VALUES.iter().map(|v| entry(v, Kind::Value, self.text(v).len())).collect()),
            Some(_) => Err(Fault::NotAFolder),
        })
    }

    fn entry(&mut self, path: &str) -> Answer<Entry> {
        Poll::Ready(Ok(match value(path)? {
            None => entry("", Kind::Folder, 0),
            Some(v) => entry(v, Kind::Value, self.text(v).len()),
        }))
    }

    fn read(&mut self, path: &str, from: u64, buffer: &mut [u8]) -> Answer<usize> {
        let text = self.text(value(path)?.ok_or(Fault::IsAFolder)?);
        let rest = text.as_bytes().get(from as usize..).unwrap_or_default();
        let n = rest.len().min(buffer.len());
        buffer[..n].copy_from_slice(&rest[..n]);
        Poll::Ready(Ok(n))
    }

    fn write(&mut self, path: &str, from: u64, data: &[u8]) -> Answer<()> {
        let value = value(path)?.ok_or(Fault::IsAFolder)?;
        if from > 0 {
            return Poll::Ready(Err(Fault::Other("a value is written in one piece".to_string())));
        }
        Poll::Ready(self.set_value(value, core::str::from_utf8(data).unwrap_or("").trim()))
    }

    fn remove(&mut self, path: &str) -> Answer<()> {
        value(path)?;
        Poll::Ready(Err(Fault::ReadOnly))
    }

    fn rename(&mut self, from: &str, _: &str) -> Answer<()> {
        value(from)?;
        Poll::Ready(Err(Fault::ReadOnly))
    }

    fn room(&mut self, _: &str) -> Answer<(u64, u64)> {
        Poll::Ready(Ok((0, 0)))
    }
}
