//! From a fresh connection to a share that can be used (MS-SMB2 3.2.4.2).

use crate::crypt::{Cipher, Signing, derive};
use crate::line::{Answer, Ask, Line, is_signed};
use crate::msg::{self, ENCRYPTS, LARGE, NEWEST, Negotiated};
use crate::ops::status;
use crate::{About, CALL_US, Core, Link, PIECE, Who, ntlm};
use alloc::{format, rc::Rc, string::{String, ToString}, vec::Vec};
use core::future::poll_fn;
use core::task::Poll;

/// Somebody has to do something before it can work: a password, a name.
pub struct Why {
    pub words: String,
    pub refused: bool,
}

impl From<&str> for Why {
    fn from(words: &str) -> Self {
        Self { words: words.into(), refused: false }
    }
}

fn refused(words: impl Into<String>) -> Why {
    Why { words: words.into(), refused: true }
}

const GUEST: u16 = 1;
const NOBODY: u16 = 2;
const SECRET: u16 = 4;
const SHARE_SECRET: u32 = 0x8000;
const DISK: u8 = 1;

const MORE: u32 = 0xC000_0016;
const NONSENSE: &str = "the server's answers make no sense";

impl Core {
    /// The answers to requests in one packet.
    async fn say_one(&self, ask: Ask) -> Result<Answer, Why> {
        let call = self.line.borrow_mut().ask(Vec::from([ask]), self.now.get());
        match call.answers().await {
            Ok(mut all) => all.pop().ok_or_else(|| NONSENSE.into()),
            Err(_) => Err(self.line.borrow().dead().unwrap_or(NONSENSE).into()),
        }
    }
}

pub async fn enter(core: Rc<Core>) -> Result<About, Why> {
    *core.line.borrow_mut() = Line::new();
    core.calls.set(true);
    let end = core.now.get() + CALL_US;
    poll_fn(|_| match core.link.get() {
        _ if core.calls.get() => Poll::Pending,
        Link::Open => Poll::Ready(Ok(())),
        Link::Closed(why) => Poll::Ready(Err(Why::from(why))),
        Link::Calling if core.now.get() > end => Poll::Ready(Err("the server doesn't answer".into())),
        Link::Calling => Poll::Pending,
    })
    .await?;

    let mut random = [0; 48];
    getrandom::fill(&mut random).map_err(|_| Why::from("no random numbers, so no login"))?;
    let (guid, salt) = random.split_at(16);
    let guid = guid.try_into().unwrap_or_default();
    core.line.borrow_mut().hash = Some([0; 64]);
    let first = core.say_one(msg::negotiate(&guid, salt.try_into().unwrap_or(&[0; 32]), &core.goal.server)).await;
    // The old ones do that when they hear something they don't know.
    let a = first.map_err(|why| if matches!(core.link.get(), Link::Closed(_)) { "the server hung up at once: perhaps it only speaks the first version of SMB, which isn't safe".into() } else { why })?;
    if a.status != 0 {
        return Err(refused("the server speaks neither SMB 2.1 nor 3: older ones aren't safe"));
    }
    let n = msg::negotiated(&a).ok_or(NONSENSE)?;
    if !msg::DIALECTS.contains(&n.dialect) || n.dialect == NEWEST && n.hash != Some(1) {
        return Err(refused("the server speaks neither SMB 2.1 nor 3: older ones aren't safe"));
    }
    let large = n.able & LARGE != 0;
    let most = |n: u32| if large { (n as usize).min(PIECE) } else { (n as usize).min(64 << 10) };
    let (reads, writes) = (most(n.most_read), most(n.most_write));
    if reads.min(writes).min(n.most_list as usize) < 4096 {
        return Err(NONSENSE.into());
    }
    core.most_read.set(reads);
    core.most_write.set(writes);
    core.line.borrow_mut().large = large;

    let begin = core.line.borrow().hash;
    let mut last = None;
    let tries = match &core.goal.who {
        Some(who) => Vec::from([who.clone()]),
        // Some servers know a guest, others let in who has no name.
        None => Vec::from([Who { user: "guest".into(), secret: ntlm::hash("") }, Who::default()]),
    };
    for who in &tries {
        {
            let line = &mut *core.line.borrow_mut();
            (line.hash, line.session) = (begin, 0);
        }
        match log_in(&core, &n, who).await {
            Ok(about) => return join(&core, &n, &guid, about).await,
            Err(why) if why.refused => last = Some(why),
            Err(why) => return Err(why),
        }
    }
    let why = last.unwrap_or_else(|| NONSENSE.into());
    Err(if core.goal.who.is_none() { refused("the server lets no guests in: it wants a user and a password (-u USER)") } else { why })
}

async fn log_in(core: &Core, n: &Negotiated, who: &Who) -> Result<About, Why> {
    let mut random = [0; 24];
    getrandom::fill(&mut random).map_err(|_| Why::from("no random numbers, so no login"))?;
    let hello = ntlm::hello();
    let a = core.say_one(msg::setup(&hello)).await?;
    if a.status != MORE {
        return Err(refused(status(a.status).to_string()));
    }
    let (_, challenge) = msg::set_up(&a).ok_or(NONSENSE)?;
    core.line.borrow_mut().session = msg::session(&a);
    let (answer, key) = ntlm::answer(who, &hello, challenge, &random, msg::file_time(core.clock.get())).ok_or("the server's login isn't one that is known here (NTLMv2)")?;
    let a = core.say_one(msg::setup(&answer)).await?;
    if a.status != 0 {
        return Err(refused(status(a.status).to_string()));
    }
    let (flags, _) = msg::set_up(&a).ok_or(NONSENSE)?;
    let line = &mut *core.line.borrow_mut();
    let hash = line.hash.take().unwrap_or([0; 64]);
    if flags & (GUEST | NOBODY) != 0 || who.user.is_empty() {
        if core.goal.who.is_some() {
            // Whoever stands in between could say so to get rid of the signatures.
            return Err(refused("the server doesn't know this user and would take anybody as a guest. Without -u it does so"));
        }
        if flags & SECRET != 0 {
            return Err(refused("the server wants encryption, which a guest has no key for"));
        }
        return Ok(About { dialect: n.dialect, ..About::default() });
    }
    // The hash has all packets in it but the last one.
    let (sign, seal, open, how) = match n.dialect {
        0x0210 => (key, key, key, Signing::Sha256),
        NEWEST => (
            derive(&key, b"SMBSigningKey\0", &hash), derive(&key, b"SMBC2SCipherKey\0", &hash), derive(&key, b"SMBS2CCipherKey\0", &hash),
            // A server that says nothing about it takes CMAC.
            match n.signing {
                None | Some(1) => Signing::Cmac,
                Some(0) => Signing::Sha256,
                Some(_) => return Err(NONSENSE.into()),
            },
        ),
        _ => (derive(&key, b"SMB2AESCMAC\0", b"SmbSign\0"), derive(&key, b"SMB2AESCCM\0", b"ServerIn \0"), derive(&key, b"SMB2AESCCM\0", b"ServerOut\0"), Signing::Cmac),
    };
    if !is_signed(&a, how, &sign) {
        return Err("the server can't prove that it knows the password too: somebody may stand in between".into());
    }
    line.signing = Some((how, sign));
    let cipher = match (n.dialect, n.cipher) {
        (NEWEST, Some(1)) | (0x0300 | 0x0302, _) if n.dialect == NEWEST || n.able & ENCRYPTS != 0 => Some(Cipher::Ccm),
        (NEWEST, Some(2)) => Some(Cipher::Gcm),
        _ => None,
    };
    line.cipher = cipher.map(|c| (c, seal, open));
    if flags & SECRET != 0 {
        encrypt(line)?;
    }
    Ok(About { dialect: n.dialect, signed: true, encrypted: line.encrypts })
}

fn encrypt(line: &mut Line) -> Result<(), Why> {
    if line.cipher.is_none() {
        return Err(refused("the server wants an encryption that isn't known here (AES-128 is)"));
    }
    line.encrypts = true;
    Ok(())
}

async fn join(core: &Core, n: &Negotiated, guid: &msg::Id, mut about: About) -> Result<About, Why> {
    let goal = &core.goal;
    let a = core.say_one(msg::tree(&format!("\\\\{}\\{}", goal.server, goal.share))).await?;
    match a.status {
        0 => {}
        // Perhaps not yet: its disk may still have to start.
        0xC000_00CC => return Err(format!("the server has no share {}", goal.share).as_str().into()),
        0xC000_0022 if goal.who.is_none() => return Err(refused(format!("{} isn't for guests: it wants a user and a password (-u USER)", goal.share))),
        0xC000_0022 => return Err(refused(format!("this user may not use {}, or the server wants something that isn't known here", goal.share))),
        s => return Err(status(s).to_string().as_str().into()),
    }
    let (tree, kind, flags) = msg::joined(&a).ok_or(NONSENSE)?;
    if kind != DISK {
        return Err(refused(format!("{} has no files in it", goal.share)));
    }
    core.line.borrow_mut().tree = tree;
    if flags & SHARE_SECRET != 0 {
        if !about.signed {
            return Err(refused("the server wants encryption, which a guest has no key for"));
        }
        encrypt(&mut core.line.borrow_mut())?;
        about.encrypted = true;
    }
    if about.signed && n.dialect != NEWEST {
        let a = core.say_one(msg::validate(guid)).await?;
        // An old server doesn't know the question, and its signature is under that.
        if a.status == 0 && msg::is_valid(&a, n) != Some(true) {
            return Err("somebody has changed what the server said first".into());
        }
    }
    Ok(about)
}
