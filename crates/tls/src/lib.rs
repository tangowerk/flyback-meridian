//! https for Beam, as a machine for bytes: what comes from the network goes in, what is said comes out, and the other way round. It has no network,
//! no clock and no random numbers of its own, all of it comes with the questions (`luneo_beam_secure`), and nothing waits.
//!
//! TLS itself is rustls, the checks of certificates are those of rustls-webpki, and whom to trust is Mozilla's list (webpki-roots). See
//! `provider.rs` for the cryptography, and docs/https.md for what all this doesn't do.
#![no_std]
#![deny(unsafe_code)]

extern crate alloc;
#[cfg(test)]
extern crate std;

mod known;
mod lock;
pub mod noise;
mod provider;
mod trust;
#[cfg(test)]
mod vectors;

use alloc::{string::ToString, sync::Arc, vec, vec::Vec};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use core::time::Duration;

pub use rustls::pki_types::TrustAnchor;
use ring::digest::{SHA256, digest};
use rustls::client::{Resumption, UnbufferedClientConnection};
use rustls::pki_types::{ServerName, UnixTime};
use rustls::time_provider::TimeProvider;
use rustls::unbuffered::{ConnectionState, EncodeError, EncryptError, UnbufferedStatus};
use rustls::{AlertDescription, CertificateError, ClientConfig, Error, RootCertStore};
use luneo_beam_secure::{Answer, Ask, MOST_CALLS, MOST_PART, PRINT, Stage, What, Why};

/// Encrypted bytes that wait for the rest of their record or message. The longest message (a chain of certificates) has 64 KB.
const MOST_WAITING: usize = 96 << 10;
/// More than one record can have beside what is said: 16 KB of it, or a message of the greeting.
const RECORD: usize = 18 << 10;

/// What the last question has said.
#[derive(Debug, Default)]
struct Clock(AtomicU64);

impl TimeProvider for Clock {
    fn current_time(&self) -> Option<UnixTime> {
        match self.0.load(Relaxed) {
            0 => None,
            now => Some(UnixTime::since_unix_epoch(Duration::from_secs(now))),
        }
    }
}

struct Call {
    id: u32,
    line: UnbufferedClientConnection,
    /// From the network, not understood yet.
    heard: Vec<u8>,
    stage: Stage,
    /// We have said goodbye.
    finished: bool,
    /// The fingerprint still has to be told, before anything else.
    tells: bool,
}

/// All connections.
pub struct Engine {
    clock: Arc<Clock>,
    config: Arc<ClientConfig>,
    /// The same without a word of http.
    other: Arc<ClientConfig>,
    /// Takes every certificate, and remembers nobody: a short greeting would show none.
    trusting: Arc<ClientConfig>,
    calls: Vec<Call>,
}

impl Default for Engine {
    fn default() -> Self {
        #[cfg(feature = "test-root")]
        {
            let root = include_bytes!("../tests/chains/root.der").split_at(2).1;
            let mut store = RootCertStore::empty();
            store.add(root.into()).expect("a root");
            Self::new(&store.roots)
        }
        #[cfg(not(feature = "test-root"))]
        Self::new(webpki_roots::TLS_SERVER_ROOTS)
    }
}

impl Engine {
    /// `roots`: who is believed.
    pub fn new(roots: &[TrustAnchor<'static>]) -> Self {
        let clock = Arc::new(Clock::default());
        let roots = RootCertStore { roots: roots.to_vec() };
        let provider = Arc::new(provider::provider());
        let anyone = Arc::new(trust::Anyone(provider.signature_verification_algorithms));
        let builder = ClientConfig::builder_with_details(provider, clock.clone());
        // It only fails for a provider without ciphers for these versions.
        let builder = builder.with_safe_default_protocol_versions().expect("versions of TLS");
        let mut trusting = builder.clone().dangerous().with_custom_certificate_verifier(anyone).with_no_client_auth();
        trusting.resumption = Resumption::disabled();
        let mut config = builder.with_root_certificates(roots).with_no_client_auth();
        config.resumption = Resumption::store(Arc::new(known::Known::default()));
        let mut other = config.clone();
        // Of its own: what the web is told about a server is no use for the others.
        other.resumption = Resumption::store(Arc::new(known::Known::default()));
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        Self { clock, config: Arc::new(config), other: Arc::new(other), trusting: Arc::new(trusting), calls: Vec::new() }
    }

    /// The answer to a question, `None`: it is none that the kernel asks.
    pub fn answer(&mut self, ask: &[u8], out: &mut Vec<u8>) -> Option<()> {
        let Ask { fresh, now, call: id, what } = Ask::read(ask)?;
        noise::stir(&fresh);
        self.clock.0.store(now, Relaxed);
        let (mut send, mut plain) = (Vec::new(), Vec::new());
        let stage = match what {
            What::Open(host) | What::Call(host) | What::Trust(host) => match self.open(id, host, &what) {
                Ok(()) => self.go(id, &[], &[], false, &mut send, &mut plain),
                Err(why) => Stage::Failed(why),
            },
            What::Go { heard, say, finish } => self.go(id, heard, say, finish, &mut send, &mut plain),
            What::Close => {
                self.calls.retain(|c| c.id != id);
                Stage::Ended
            }
        };
        Answer { call: id, stage, send: &send, plain: &plain }.put(out);
        Some(())
    }

    fn open(&mut self, id: u32, host: &str, what: &What) -> Result<(), Why> {
        // One that has the same number is of a kernel that has forgotten it.
        self.calls.retain(|c| c.id != id);
        if self.calls.len() >= MOST_CALLS {
            return Err(Why::Full);
        }
        // `a.example.` is the same computer, but no certificate says so.
        let host = host.strip_suffix('.').unwrap_or(host).to_string();
        let name = ServerName::try_from(host).map_err(|_| Why::NoName)?;
        let line = UnbufferedClientConnection::new(match what {
            What::Trust(_) => &self.trusting,
            What::Call(_) => &self.other,
            _ => &self.config,
        }.clone(), name).map_err(|e| why(&e))?;
        self.calls.push(Call { id, line, heard: Vec::new(), stage: Stage::Opening, finished: false, tells: matches!(what, What::Trust(_)) });
        Ok(())
    }

    fn go(&mut self, id: u32, heard: &[u8], say: &[u8], finish: bool, send: &mut Vec<u8>, plain: &mut Vec<u8>) -> Stage {
        let Some(at) = self.calls.iter().position(|c| c.id == id) else { return Stage::Failed(Why::Garbled) };
        let call = &mut self.calls[at];
        let stage = call.go(heard, say, finish, send, plain).unwrap_or_else(|e| Stage::Failed(why(&e)));
        call.stage = stage;
        if let Stage::Failed(_) = stage {
            // What came before that is still right.
            self.calls.remove(at);
        }
        stage
    }
}

impl Call {
    fn go(&mut self, heard: &[u8], mut say: &[u8], finish: bool, send: &mut Vec<u8>, plain: &mut Vec<u8>) -> Result<Stage, Error> {
        if self.stage == Stage::Ended {
            // Whatever comes behind its goodbye isn't of the other side.
            return Ok(Stage::Ended);
        }
        if self.heard.len() + heard.len() > MOST_WAITING {
            return Err(Error::General("too much".to_string()));
        }
        self.heard.extend_from_slice(heard);
        let mut done = 0;
        let mut waiting = Vec::new();
        let mut stage = self.stage;
        loop {
            let UnbufferedStatus { mut discard, state, .. } = self.line.process_tls_records(&mut self.heard[done..]);
            let mut more = true;
            match state? {
                ConnectionState::EncodeTlsData(mut data) => {
                    let from = waiting.len();
                    waiting.resize(from + RECORD, 0);
                    let len = match data.encode(&mut waiting[from..]) {
                        Ok(len) => len,
                        Err(EncodeError::InsufficientSize(size)) => {
                            waiting.resize(from + size.required_size, 0);
                            data.encode(&mut waiting[from..]).map_err(|_| Error::EncryptError)?
                        }
                        Err(_) => return Err(Error::EncryptError),
                    };
                    waiting.truncate(from + len);
                }
                ConnectionState::TransmitTlsData(data) => {
                    send.append(&mut waiting);
                    data.done();
                }
                ConnectionState::ReadTraffic(mut traffic) => {
                    while let Some(record) = traffic.next_record() {
                        let record = record?;
                        discard += record.discard;
                        plain.extend_from_slice(record.payload);
                    }
                }
                // All certificates are checked before this, and that the other side has the key for them.
                ConnectionState::WriteTraffic(mut traffic) => {
                    stage = Stage::Open;
                    let mut put = |write: &mut dyn FnMut(&mut [u8]) -> Result<usize, EncryptError>| {
                        let from = send.len();
                        send.resize(from + RECORD, 0);
                        let len = write(&mut send[from..]).map_err(|_| Error::EncryptError)?;
                        send.truncate(from + len);
                        Ok::<_, Error>(())
                    };
                    if !say.is_empty() && !self.finished {
                        put(&mut |out| traffic.encrypt(say, out))?;
                        say = &[];
                    } else if finish && !self.finished {
                        put(&mut |out| traffic.queue_close_notify(out))?;
                        self.finished = true;
                    } else {
                        more = false;
                    }
                }
                ConnectionState::BlockedHandshake => more = false,
                ConnectionState::PeerClosed | ConnectionState::Closed => {
                    stage = Stage::Ended;
                    more = false;
                }
                // Early data is for servers.
                _ => return Err(Error::General("a state that a client doesn't have".to_string())),
            }
            done += discard;
            if !more {
                break;
            }
            if send.len().max(plain.len() + PRINT) > MOST_PART {
                return Err(Error::General("too much".to_string()));
            }
        }
        self.heard.drain(..done);
        // Nothing was said before the greeting is over, so all of it is of this turn.
        if self.tells && stage != Stage::Opening {
            let shown = self.line.peer_certificates().and_then(|c| c.first()).ok_or(Error::NoCertificatesPresented)?;
            plain.splice(..0, digest(&SHA256, shown).as_ref().iter().copied());
            self.tells = false;
        }
        Ok(stage)
    }
}

fn why(error: &Error) -> Why {
    #[allow(deprecated)]
    match error {
        Error::InvalidCertificate(wrong) => match wrong {
            CertificateError::Expired | CertificateError::ExpiredContext { .. } => Why::Expired,
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => Why::NotYet,
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => Why::WrongName,
            CertificateError::UnknownIssuer => Why::Unknown,
            CertificateError::UnsupportedSignatureAlgorithm | CertificateError::UnsupportedSignatureAlgorithmContext { .. }
            | CertificateError::UnsupportedSignatureAlgorithmForPublicKeyContext { .. } => Why::Weak,
            _ => Why::Certificate,
        },
        Error::NoCertificatesPresented => Why::Certificate,
        Error::PeerIncompatible(_) => Why::NothingInCommon,
        Error::AlertReceived(AlertDescription::HandshakeFailure | AlertDescription::ProtocolVersion | AlertDescription::InsufficientSecurity) => Why::NothingInCommon,
        Error::AlertReceived(_) => Why::Refused,
        _ => Why::Garbled,
    }
}
