//! Flyback over the system's own `ssh` and `sftp`: keys, known hosts and encryption are theirs, and nothing is kept here.

use flyback_control::{Answer, Ask, NAME, take};
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc::{Receiver, RecvTimeoutError, channel}};
use std::thread;
use std::time::{Duration, Instant};

/// Longer than any picture.
const LONGEST: usize = 32 << 20;
/// What a command says beyond this is cut off.
const MOST_TEXT: usize = 100_000;

pub struct Flyback {
    address: String,
    /// For `ssh` and `sftp`.
    options: Vec<String>,
    control: Option<Control>,
}

/// The connection for screen and keys. While it is there the TV set says so.
struct Control {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Vec<u8>>,
    errors: Arc<Mutex<String>>,
    /// Ends when `ssh` has said its last word.
    listener: thread::JoinHandle<()>,
}

impl Drop for Control {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// How a command went.
pub struct Output {
    pub code: Option<i32>,
    pub out: Vec<u8>,
    pub errors: String,
}

/// What `ssh` complains about, and what helps.
fn explain(address: &str, errors: &str) -> String {
    let hint = if errors.contains("Permission denied") {
        format!("\nThis PC isn't paired: somebody types `ssh pair` at the device, then `ssh {address}` here in a terminal, and says yes at the device.")
    } else if errors.contains("Host key verification failed") {
        format!("\nThis PC doesn't know the device yet, or it is another one: call `ssh {address}` in a terminal and compare the fingerprint with the one `ssh` shows on the device.")
    } else if ["Connection refused", "Connection closed", "Connection reset", "Broken pipe", "timed out"].iter().any(|e| errors.contains(e)) {
        "\nIs the device on? It answers nobody after `ssh off`, and as long as no PC is paired: `ssh pair` there.".to_string()
    } else {
        String::new()
    };
    format!("{}{hint}", errors.trim())
}

/// Collects all of it, for whoever looks later.
fn collect(mut from: impl Read + Send + 'static) -> (Arc<Mutex<Vec<u8>>>, thread::JoinHandle<()>) {
    let all = Arc::new(Mutex::new(Vec::new()));
    let to = all.clone();
    let reader = thread::spawn(move || {
        let mut data = [0; 8192];
        while let Ok(n @ 1..) = from.read(&mut data) {
            let mut all = to.lock().unwrap();
            let room = MOST_TEXT.saturating_sub(all.len());
            all.extend(&data[..n.min(room)]);
        }
    });
    (all, reader)
}

impl Flyback {
    pub fn new(address: String, options: Vec<String>) -> Self {
        Self { address, options, control: None }
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        // Nobody is there to answer a question.
        command.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=10"]).args(&self.options);
        command
    }

    /// Gives screen and keys back.
    pub fn hang_up(&mut self) {
        self.control = None;
    }

    fn call(&self) -> Result<Control, String> {
        let mut command = self.command("ssh");
        command.args(["-T", "-s", "--", &self.address, NAME]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().map_err(|e| format!("ssh: {e}"))?;
        let (input, mut output, mut complaints) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let errors = Arc::new(Mutex::new(String::new()));
        let to = errors.clone();
        let listener = thread::spawn(move || {
            let mut data = [0; 1024];
            while let Ok(n @ 1..) = complaints.read(&mut data) {
                to.lock().unwrap().push_str(&String::from_utf8_lossy(&data[..n]));
            }
        });
        let (tell, messages) = channel();
        thread::spawn(move || {
            let (mut data, mut all) = (vec![0; 65536], Vec::new());
            while let Ok(n @ 1..) = output.read(&mut data) {
                all.extend(&data[..n]);
                while let Ok(Some(message)) = take(&mut all, LONGEST) {
                    if tell.send(message).is_err() {
                        return;
                    }
                }
            }
        });
        Ok(Control { child, input, messages, errors, listener })
    }

    /// Asks Flyback something; `within`: so long it may take beside the way there.
    pub fn ask(&mut self, ask: &Ask, within: Duration) -> Result<Answer, String> {
        let mut control = match self.control.take() {
            Some(control) => control,
            None => self.call()?,
        };
        let sent = control.input.write_all(&ask.write()).and_then(|()| control.input.flush());
        let answer = control.messages.recv_timeout(within + Duration::from_secs(20));
        if let Ok(message) = answer {
            // Without the connection if it speaks another version.
            let answer = Answer::read(&message).ok_or("the device answers in another version: update it or this program on the PC, so that both are from the same release")?;
            self.control = Some(control);
            return Ok(answer);
        }
        // Its last words may still be on their way, on a busy computer for longer.
        let end = Instant::now() + Duration::from_millis(if matches!(answer, Err(RecvTimeoutError::Timeout)) { 100 } else { 3000 });
        while !control.listener.is_finished() && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        let errors = control.errors.lock().unwrap().clone();
        Err(match (sent, answer) {
            _ if !errors.trim().is_empty() => explain(&self.address, &errors),
            (Ok(()), Err(RecvTimeoutError::Timeout)) => "the device doesn't answer".to_string(),
            _ => "the connection is gone, and nothing is held any more: is this program on the PC from the same release as the device?".to_string(),
        })
    }

    /// Runs a program to its end, or until it takes too long.
    fn finish(mut command: Command, input: &[u8], within: Duration) -> Result<Output, String> {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        // Closed at once: whoever reads hears that there is no more.
        let _ = child.stdin.take().unwrap().write_all(input);
        let ((out, a), (errors, b)) = (collect(child.stdout.take().unwrap()), collect(child.stderr.take().unwrap()));
        let end = Instant::now() + within;
        let code = loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(status) => break Some(status.code().unwrap_or(-1)),
                None if Instant::now() > end => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                None => thread::sleep(Duration::from_millis(10)),
            }
        };
        let _ = (a.join(), b.join());
        let (out, errors) = (std::mem::take(&mut *out.lock().unwrap()), String::from_utf8_lossy(&errors.lock().unwrap()).into_owned());
        Ok(Output { code, out, errors })
    }

    /// A line for the shell.
    pub fn run(&self, line: &str, within: Duration) -> Result<Output, String> {
        let mut command = self.command("ssh");
        // The space: `ssh` takes a word with a dash for an option of its own, also behind the address.
        command.args(["-T", "--", &self.address, &format!(" {line}")]);
        let output = Self::finish(command, &[], within)?;
        if output.code == Some(255) {
            return Err(explain(&self.address, &output.errors));
        }
        Ok(output)
    }

    /// Says something to a subsystem and returns all that it answers until it ends.
    pub fn subsystem(&self, name: &str, input: &[u8], within: Duration) -> Result<Vec<u8>, String> {
        let mut command = self.command("ssh");
        command.args(["-T", "-s", "--", &self.address, name]);
        let output = Self::finish(command, input, within)?;
        match output.code {
            Some(0) => Ok(output.out),
            None => Err("the device doesn't answer".to_string()),
            _ => Err(explain(&self.address, &output.errors)),
        }
    }

    /// Where `ssh` would go for this address, which may be a name of its own configuration.
    pub fn host(&self) -> Result<String, String> {
        let mut command = Command::new("ssh");
        command.args(&self.options).args(["-G", "--", &self.address]);
        let output = Self::finish(command, &[], Duration::from_secs(10))?;
        let words = String::from_utf8_lossy(&output.out);
        let host = words.lines().find_map(|l| l.strip_prefix("hostname ")).map(str::to_string);
        host.ok_or_else(|| explain(&self.address, &output.errors))
    }

    /// `put` or `get`: one file.
    pub fn copy(&self, order: &str, from: &str, to: &str, within: Duration) -> Result<(), String> {
        let line = format!("{order} {} {}\n", quoted(from)?, quoted(to)?);
        let mut command = self.command("sftp");
        command.args(["-q", "-b", "-", "--", &self.address]);
        let output = Self::finish(command, line.as_bytes(), within)?;
        match output.code {
            Some(0) => Ok(()),
            None => Err("it took too long; a part of the file may be there".to_string()),
            _ => Err(explain(&self.address, &output.errors)),
        }
    }
}

/// A name for `sftp`, in which nothing means anything.
fn quoted(path: &str) -> Result<String, String> {
    if path.chars().any(char::is_control) {
        return Err("a name with a line break or the like can't be copied".to_string());
    }
    let mut out = String::from("\"");
    for c in path.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    Ok(out + "\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_names() {
        assert_eq!(quoted(r#"/a "b" \c*"#).unwrap(), r#""/a \"b\" \\c*""#);
        assert!(quoted("a\nrm b").is_err());
    }

    #[test]
    fn says_what_helps() {
        assert!(explain("beam", "me@flyback: Permission denied (publickey).").contains("ssh pair"));
        // The last one if it is refused just when `ssh` begins to talk.
        for words in ["Connection refused", "Connection closed by 192.0.2.1 port 22", "banner exchange: Connection to 192.0.2.1 port 22: Broken pipe"] {
            assert!(explain("beam", words).contains("`ssh pair` there"), "{words}");
        }
    }

    #[test]
    fn a_program_that_takes_too_long_ends() {
        let mut sleep = Command::new("sleep");
        sleep.arg("30");
        assert_eq!(Flyback::finish(sleep, &[], Duration::from_millis(50)).unwrap().code, None);
    }
}
