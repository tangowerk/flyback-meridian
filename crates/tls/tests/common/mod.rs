//! A server beside the engine, and the made-up certificates (chains/make.sh).
#![allow(dead_code)]

use luneo_beam_secure::{Answer, Ask, FRESH, PIECE, Stage, What};
use luneo_beam_tls::{Engine, TrustAnchor};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::sign::CertifiedKey;
use rustls::{ServerConfig, ServerConnection, SupportedProtocolVersion};
use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;

/// 2027-01-15
pub const NOW: u64 = 1_800_000_000;

pub fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../tls/tests/chains/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

pub fn chain(name: &str) -> Vec<CertificateDer<'static>> {
    let mut rest = &file(&format!("{name}.der"))[..];
    let mut all = Vec::new();
    while let Some(len) = rest.split_off(..2) {
        all.push(CertificateDer::from(rest.split_off(..u16::from_be_bytes([len[0], len[1]]) as usize).unwrap().to_vec()));
    }
    all
}

pub fn engine() -> Engine {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(chain("root").remove(0)).unwrap();
    Engine::new(&roots.roots.into_iter().collect::<Vec<TrustAnchor>>())
}

#[derive(Debug)]
struct Always(Arc<CertifiedKey>);

impl rustls::server::ResolvesServerCert for Always {
    fn resolve(&self, _: rustls::server::ClientHello) -> Option<Arc<CertifiedKey>> {
        Some(self.0.clone())
    }
}

pub const BOTH: &[&SupportedProtocolVersion] = &[&rustls::version::TLS13, &rustls::version::TLS12];

pub fn server(certificates: &str, key: &str, versions: &[&'static SupportedProtocolVersion]) -> Arc<ServerConfig> {
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let key = provider.key_provider.load_private_key(PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(file(&format!("{key}.key"))))).unwrap();
    let key = Arc::new(CertifiedKey::new(chain(certificates), key));
    Arc::new(ServerConfig::builder_with_provider(Arc::new(provider)).with_protocol_versions(versions).unwrap().with_no_client_auth().with_cert_resolver(Arc::new(Always(key))))
}

pub struct Said {
    pub stage: Stage,
    pub send: Vec<u8>,
    pub plain: Vec<u8>,
}

impl fmt::Debug for Said {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{:?}, {} to send, {} said", self.stage, self.send.len(), self.plain.len())
    }
}

pub fn ask(engine: &mut Engine, now: u64, call: u32, what: What) -> Said {
    let mut question = Vec::new();
    Ask { fresh: [(now + call as u64) as u8; FRESH], now, call, what }.put(&mut question);
    let mut answer = Vec::new();
    engine.answer(&question, &mut answer).expect("an answer");
    let Answer { call: id, stage, send, plain } = Answer::read(&answer).unwrap();
    assert_eq!(id, call);
    Said { stage, send: send.to_vec(), plain: plain.to_vec() }
}

/// Both ends of a connection.
pub struct Pair {
    pub server: ServerConnection,
    pub call: u32,
    pub stage: Stage,
    /// What each has heard.
    pub client_heard: Vec<u8>,
    pub server_heard: Vec<u8>,
    /// Encrypted bytes that came from the server.
    pub carried: usize,
    /// Bytes in one piece from the server.
    pub piece: usize,
}

impl Pair {
    pub fn new(engine: &mut Engine, config: &Arc<ServerConfig>, call: u32, host: &str, now: u64) -> Self {
        Self::open(engine, config, call, What::Open(host), now)
    }

    pub fn open(engine: &mut Engine, config: &Arc<ServerConfig>, call: u32, what: What, now: u64) -> Self {
        let mut pair = Self { server: ServerConnection::new(config.clone()).unwrap(), call, stage: Stage::Opening, client_heard: Vec::new(), server_heard: Vec::new(), carried: 0, piece: PIECE };
        let said = ask(engine, now, call, what);
        pair.take(said);
        pair.settle(engine, now);
        pair
    }

    fn take(&mut self, said: Said) {
        self.stage = said.stage;
        self.client_heard.extend(said.plain);
        let mut rest = &said.send[..];
        while !rest.is_empty() {
            self.server.read_tls(&mut rest).unwrap();
            let _ = self.server.process_new_packets();
            let _ = self.server.reader().read_to_end(&mut self.server_heard);
        }
    }

    pub fn say(&mut self, engine: &mut Engine, now: u64, say: &[u8], finish: bool) {
        let said = ask(engine, now, self.call, What::Go { heard: &[], say, finish });
        self.take(said);
    }

    /// Until neither has anything more for the other.
    pub fn settle(&mut self, engine: &mut Engine, now: u64) {
        while self.server.wants_write() {
            let mut out = Vec::new();
            while self.server.wants_write() {
                self.server.write_tls(&mut out).unwrap();
            }
            self.carried += out.len();
            for piece in out.chunks(self.piece) {
                if matches!(self.stage, Stage::Failed(_)) {
                    return;
                }
                let said = ask(engine, now, self.call, What::Go { heard: piece, say: &[], finish: false });
                self.take(said);
            }
        }
    }

    pub fn serve(&mut self, engine: &mut Engine, now: u64, data: &[u8]) {
        for part in data.chunks(32 << 10) {
            self.server.writer().write_all(part).unwrap();
            self.settle(engine, now);
        }
    }
}
