//! The other side is OpenSSL (the program `openssl`), which shares no line of code with ours: every cipher, curve and kind of key that we offer.

mod common;

use common::{ask, chain, engine, file};
use luneo_beam_secure::{Stage, What, Why};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

struct Server(Child, u16);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn server(certificates: &str, key: &str, options: &str) -> Server {
    // Each test, and each server in it, has files of its own.
    let folder = std::env::temp_dir().join(format!("luneo-beam-tls-{}-{certificates}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::create_dir_all(&folder).unwrap();
    let pem = |kind: &str, der: &[u8]| {
        let der_file = folder.join("der");
        std::fs::write(&der_file, der).unwrap();
        let out = Command::new("openssl").args([kind, "-inform", "DER", "-in"]).arg(&der_file).output().expect("the program openssl");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        out.stdout
    };
    std::fs::write(folder.join("key"), pem("pkey", &file(&format!("{key}.key")))).unwrap();
    let all: Vec<_> = chain(certificates).iter().map(|c| pem("x509", c)).collect();
    std::fs::write(folder.join("leaf"), &all[0]).unwrap();
    std::fs::write(folder.join("chain"), all[1..].concat()).unwrap();
    let mut child = Command::new("openssl")
        .args(["s_server", "-accept", "127.0.0.1:0", "-www", "-cert", "leaf", "-key", "key", "-cert_chain", "chain"])
        .args(options.split_whitespace())
        .current_dir(&folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut words = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    while !line.starts_with("ACCEPT") {
        line.clear();
        assert!(words.read_line(&mut line).unwrap() > 0, "openssl s_server {options}: ended");
    }
    // It tells of each connection, too: somebody has to listen.
    std::thread::spawn(move || std::io::copy(&mut words, &mut std::io::sink()));
    std::fs::remove_dir_all(&folder).unwrap();
    Server(child, line.trim().rsplit_once(':').unwrap().1.parse().unwrap())
}

/// Its page tells what it has agreed on.
fn page(server: &Server) -> Result<String, Why> {
    let (mut engine, now) = (engine(), common::NOW);
    let mut line = TcpStream::connect(("127.0.0.1", server.1)).unwrap();
    line.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut said = ask(&mut engine, now, 1, What::Open("a.example"));
    let (mut asked, mut page) = (false, Vec::new());
    loop {
        page.extend(&said.plain);
        // It may have hung up on us.
        let _ = line.write_all(&said.send);
        match said.stage {
            Stage::Failed(why) => return Err(why),
            Stage::Open if !asked => {
                asked = true;
                said = ask(&mut engine, now, 1, What::Go { heard: &[], say: b"GET / HTTP/1.0\r\n\r\n", finish: false });
                continue;
            }
            Stage::Ended => return Ok(String::from_utf8_lossy(&page).into_owned()),
            _ => {}
        }
        let mut heard = [0; 4096];
        let n = line.read(&mut heard).unwrap_or(0);
        assert!(n > 0, "cut off, {:?}", String::from_utf8_lossy(&page));
        said = ask(&mut engine, now, 1, What::Go { heard: &heard[..n], say: &[], finish: false });
    }
}

fn agrees(certificates: &str, key: &str, options: &str, wanted: &[&str]) {
    let page = page(&server(certificates, key, options)).unwrap_or_else(|why| panic!("{options}: {why:?}"));
    for word in wanted {
        assert!(page.contains(word), "{options}: no {word} in {page}");
    }
}

#[test]
fn what_we_like_best() {
    agrees("good", "leaf", "", &["New, TLSv1.3, Cipher is TLS_CHACHA20_POLY1305_SHA256", "Supported groups: x25519:secp256r1:secp384r1"]);
    agrees("good", "leaf", "-tls1_2", &["New, TLSv1.2, Cipher is ECDHE-ECDSA-CHACHA20-POLY1305"]);
}

#[test]
fn all_of_the_new_version() {
    for cipher in ["TLS_CHACHA20_POLY1305_SHA256", "TLS_AES_128_GCM_SHA256", "TLS_AES_256_GCM_SHA384"] {
        // The last two aren't in our greeting, so it has to ask for them.
        for (curve, name) in [("X25519", "x25519"), ("P-256", "secp256r1"), ("P-384", "secp384r1")] {
            for (certificates, key) in [("good", "leaf"), ("good_p384", "leaf"), ("good_rsa", "rsaleaf")] {
                agrees(certificates, key, &format!("-tls1_3 -ciphersuites {cipher} -groups {curve}"), &[&format!("New, TLSv1.3, Cipher is {cipher}"), &format!("Shared groups: {name}\n")]);
            }
        }
    }
}

#[test]
fn all_of_the_old_version() {
    for cipher in ["CHACHA20-POLY1305", "AES128-GCM-SHA256", "AES256-GCM-SHA384"] {
        for curve in ["X25519", "P-256", "P-384"] {
            for (certificates, key, kind) in [("good", "leaf", "ECDSA"), ("good_rsa", "rsaleaf", "RSA")] {
                let cipher = format!("ECDHE-{kind}-{cipher}");
                agrees(certificates, key, &format!("-tls1_2 -cipher {cipher} -groups {curve}"), &[&format!("New, TLSv1.2, Cipher is {cipher}")]);
            }
        }
    }
}

/// Servers that only know what is too old or too weak.
#[test]
fn nothing_weak() {
    for options in [
        "-tls1_1 -cipher ALL:@SECLEVEL=0", "-tls1_2 -cipher AES128-GCM-SHA256", "-tls1_2 -cipher DHE-RSA-AES128-GCM-SHA256", "-tls1_2 -cipher ECDHE-RSA-AES128-SHA",
        "-tls1_2 -cipher ECDHE-RSA-AES256-SHA384", "-tls1_3 -ciphersuites TLS_AES_128_CCM_SHA256", "-tls1_3 -groups P-521",
        "-tls1_3 -sigalgs rsa_pkcs1_sha256", "-tls1_2 -sigalgs RSA+SHA1 -cipher ALL:@SECLEVEL=0",
    ] {
        let why = page(&server("good_rsa", "rsaleaf", options)).map(|page| panic!("{options}: {page}")).unwrap_err();
        assert_eq!(why, Why::NothingInCommon, "{options}");
    }
}

/// The new version is hidden from us by somebody in between: the server's numbers tell (RFC 8446, 4.1.3).
#[test]
fn nobody_takes_the_new_version_away() {
    let server = server("good", "leaf", "");
    let mut line = TcpStream::connect(("127.0.0.1", server.1)).unwrap();
    line.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let (mut engine, now) = (engine(), common::NOW);
    let mut hello = ask(&mut engine, now, 1, What::Open("a.example")).send;
    // supported_versions: 1.3 and 1.2, and in its place 1.2 twice.
    let at = hello.windows(9).position(|w| w == [0, 43, 0, 5, 4, 3, 4, 3, 3]).expect("the versions");
    hello[at + 6] = 3;
    line.write_all(&hello).unwrap();
    let mut heard = [0; 4096];
    let stage = loop {
        let n = line.read(&mut heard).unwrap();
        let said = ask(&mut engine, now, 1, What::Go { heard: &heard[..n], say: &[], finish: false });
        if said.stage != Stage::Opening || n == 0 {
            break said.stage;
        }
    };
    assert_eq!(stage, Stage::Failed(Why::Garbled));
}
