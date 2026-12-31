//! Small lists that commands keep as texts of the user: they can be changed with `edit`, too.

use crate::{
    history, net, path,
    safe::Writer,
    text,
    work::{Ctx, Res, says},
};
use alloc::{format, string::String, vec::Vec};

/// Nobody's list is longer.
const LARGEST: u64 = 256 << 10;

/// `None`: there is none yet.
pub async fn load(ctx: &Ctx, file: &'static str) -> Res<Option<String>> {
    let Some(size) = history::size(ctx, file).await.map_err(|f| says(file, &f))? else { return Ok(None) };
    if size > LARGEST {
        return Err(format!("{} is too long", path::shown(file)));
    }
    let mut data = Vec::new();
    while (data.len() as u64) < size {
        let piece = ctx.read(file, data.len() as u64, 8 << 10).await?;
        if piece.is_empty() {
            break;
        }
        data.extend(piece);
    }
    Ok(Some(text::decode(&data)))
}

pub async fn save(ctx: &Ctx, file: &'static str, all: String) -> Res<()> {
    // A new card has no home yet. If none can be made the writing tells.
    let _ = ctx.make_folder(path::HOME).await;
    let mut writer = Writer::on(ctx, file, true).await;
    let mut done = writer.write(all.into_bytes()).await;
    if done.is_ok() {
        done = writer.finish().await;
    }
    if done.is_err() {
        writer.give_up().await;
    }
    done.map_err(|f| says(file, &f))
}

/// Which server, and what else a command wants to know about it: lines like `name: value`.
#[derive(Clone, Default)]
pub struct Settings {
    pub text: String,
    pub host: String,
    pub port: Option<u16>,
    pub secure: bool,
}

impl Settings {
    /// `ports`: the one without TLS and the one with it.
    pub fn read(ports: (u16, u16), text: String) -> Self {
        let mut all = Self { text, ..Self::default() };
        let server = String::from(all.get("server"));
        let mut words = server.split_whitespace();
        all.host = words.next().unwrap_or_default().into();
        for word in words {
            if word.eq_ignore_ascii_case("tls") { all.secure = true } else { all.port = word.parse().ok() }
        }
        all.secure |= all.port == Some(ports.1);
        all
    }

    /// Nothing if it isn't there.
    pub fn get(&self, name: &str) -> &str {
        let lines = self.text.lines().filter_map(|l| l.split_once(':'));
        lines.rev().find(|(n, _)| n.trim() == name).map_or("", |(_, value)| value.trim())
    }

    /// The same text with another line for this name; all others stay as somebody wrote them. `new`: how a text begins that isn't there yet.
    pub fn with(&self, new: &str, name: &str, value: &str) -> String {
        let is_it = |l: &str| l.split_once(':').is_some_and(|(n, _)| n.trim() == name);
        let old: String = self.text.lines().filter(|l| !is_it(l)).map(|l| format!("{l}\n")).collect();
        format!("{}{name}: {value}\n", if self.text.is_empty() { new } else { &old })
    }

    pub fn port(&self, ports: (u16, u16)) -> u16 {
        self.port.unwrap_or(if self.secure { ports.1 } else { ports.0 })
    }

    /// Another server: `name`, `name:port`, `name port`.
    pub fn place(&self, typed: &str, ports: (u16, u16)) -> Res<Self> {
        let (host, port) = typed.trim().split_once([' ', ':']).map_or((typed.trim(), None), |(h, p)| (h, Some(p)));
        let port = port.map(|p| net::port(p.trim())).transpose()?;
        if !luneo_beam_classic::is_host(host) {
            return Err(format!("{host}: that is no name of a server"));
        }
        Ok(Self { host: host.into(), port, secure: port == Some(ports.1), ..self.clone() })
    }

    /// What `server` is then.
    pub fn line(&self) -> String {
        format!("{}{}{}", self.host, self.port.map_or(String::new(), |p| format!(" {p}")), if self.secure { " tls" } else { "" })
    }
}
