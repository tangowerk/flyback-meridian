//! Runs an app's program for the Pi on a PC, with qemu-aarch64. For that it becomes a program for Linux: its parts lie where Flyback puts them, with the
//! same rights, and beside them a few instructions that ask it one question after the other and write down the answers. Where it wants to go back to
//! Flyback (`svc #0`), says its last words (`svc #1`) or wants the graphics chip (`svc #2`) it jumps there instead.

use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

use flyback_app::answer::{Bytes, Report};
use flyback_app::ask::{Ask, Start};
use flyback_package::{BASE, BLOCK, PICTURE, PICTURES, Parts, Plan, ROOM, about::About};

use super::Result;

const QEMU: &str = "qemu-aarch64";
/// For all of it.
const LONGEST: Duration = Duration::from_secs(120);
/// Of all pictures: the questions have to have room before the program.
const MOST: u32 = 2000;

/// What asks. `state` lies right behind it: the stack, the entry, the next question, a piece of memory to be written down, too, and a place for a number.
/// Then the questions: length, address and length of that memory, and the question itself, up to a multiple of 8.
#[rustfmt::skip]
const STUB: &[(u32, &str)] = &[
    // start:
    (0x10000793, "adr x19, <state>"),
    (0xf9400269, "ldr x9, [x19]"),
    (0x9100013f, "mov sp, x9"),
    (0xf9400a69, "ldr x9, [x19, #0x10]"),
    (0xa8c15121, "ldp x1, x20, [x9], #0x10"),
    (0xb4000501, "cbz x1, <leave>"),
    (0xf8408535, "ldr x21, [x9], #0x8"),
    (0xaa0903e0, "mov x0, x9"),
    (0x8b010129, "add x9, x9, x1"),
    (0x91001d29, "add x9, x9, #0x7"),
    (0x927df129, "and x9, x9, #0xfffffffffffffff8"),
    (0xf9000a69, "str x9, [x19, #0x10]"),
    (0xa901d674, "stp x20, x21, [x19, #0x18]"),
    (0xd2800022, "mov x2, #0x1"),
    (0xd2800003, "mov x3, #0x0"),
    (0xf9400669, "ldr x9, [x19, #0x8]"),
    (0xd61f0120, "br x9"),
    // back:
    (0x10000573, "adr x19, <state>"),
    (0xaa0003f4, "mov x20, x0"),
    (0xaa0103f5, "mov x21, x1"),
    (0xf9001661, "str x1, [x19, #0x28]"),
    (0x9100a261, "add x1, x19, #0x28"),
    (0xd2800102, "mov x2, #0x8"),
    (0x94000019, "bl <out>"),
    (0xaa1403e1, "mov x1, x20"),
    (0xaa1503e2, "mov x2, x21"),
    (0x94000016, "bl <out>"),
    (0xa9418a61, "ldp x1, x2, [x19, #0x18]"),
    (0x94000014, "bl <out>"),
    (0x17ffffe3, "b <start>"),
    // last:
    (0x100003d3, "adr x19, <state>"),
    (0xaa0003f4, "mov x20, x0"),
    (0xaa0103f5, "mov x21, x1"),
    (0x92800009, "mov x9, #-0x1"),
    (0xf9001669, "str x9, [x19, #0x28]"),
    (0x9100a261, "add x1, x19, #0x28"),
    (0xd2800102, "mov x2, #0x8"),
    (0x9400000b, "bl <out>"),
    (0xaa1403e1, "mov x1, x20"),
    (0xaa1503e2, "mov x2, x21"),
    (0x94000008, "bl <out>"),
    (0xd2800000, "mov x0, #0x0"),
    (0x14000004, "b <end>"),
    // chip:
    (0xd2800080, "mov x0, #0x4"),
    (0x14000002, "b <end>"),
    // leave:
    (0xd2800000, "mov x0, #0x0"),
    // end:
    (0xd2800ba8, "mov x8, #0x5d"),
    (0xd4000001, "svc #0"),
    // out:
    (0xb4000122, "cbz x2, <out+0x24>"),
    (0xd2800020, "mov x0, #0x1"),
    (0xd2800808, "mov x8, #0x40"),
    (0xd4000001, "svc #0"),
    (0xf100001f, "cmp x0, #0x0"),
    (0x54ffff2d, "b.le <end>"),
    (0x8b000021, "add x1, x1, x0"),
    (0xcb000042, "sub x2, x2, x0"),
    (0x17fffff8, "b <out>"),
    (0xd65f03c0, "ret"),
    (0xd503201f, "nop"),
    (0xd503201f, "nop"),
];
/// Where `back`, `last` and `chip` are in it, for `svc #0`, `#1` and `#2`.
const PLACES: [usize; 3] = [0x44, 0x78, 0xAC];
const STATE: usize = 6 * 8;
/// It has 1 MB right before the program, so that a jump reaches it.
const AT: usize = BASE - (1 << 20);
/// And before that a stack, as large as Flyback's.
const STACK: std::ops::Range<usize> = BASE - (8 << 20)..BASE - (6 << 20);

pub struct Ran {
    /// The number, the width, and the picture.
    pub pictures: Vec<(u32, usize, Vec<u32>)>,
    pub count: u32,
    /// It asked for something, and nobody answers here.
    pub waits: bool,
    pub over: bool,
}

pub fn is_there() -> bool {
    Command::new(QEMU).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

/// The program with other ways out. The counter that Flyback lets an app read Linux doesn't, but another one with the same number.
fn turned(code: &[u8]) -> Vec<u8> {
    let mut out = code.to_vec();
    for (i, word) in out.as_chunks_mut().0.iter_mut().enumerate() {
        let is = u32::from_le_bytes(*word);
        let to = match is {
            0xD400_0001 | 0xD400_0021 | 0xD400_0041 => {
                let way = AT as i64 + PLACES[(is >> 5) as usize & 3] as i64 - (BASE + 4 * i) as i64;
                0x1400_0000 | (way >> 2) as u32 & 0x03FF_FFFF
            }
            _ if is & !31 == 0xD53B_E020 => 0xD53B_E040 | is & 31,
            _ => continue,
        };
        *word = to.to_le_bytes();
    }
    out
}

/// A program for Linux of these pieces: address, contents, bytes in memory, rights (4 read, 2 write, 1 execute).
fn linux(entry: usize, pieces: &[(usize, &[u8], usize, u32)]) -> Vec<u8> {
    const PAGE: usize = 4096;
    let mut out = Vec::from(*b"\x7fELF\x02\x01\x01\0\0\0\0\0\0\0\0\0\x02\0\xB7\0\x01\0\0\0");
    for n in [entry as u64, 64, 0] {
        out.extend(n.to_le_bytes());
    }
    for n in [0u16, 0, 64, 56, pieces.len() as u16, 0, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    let mut at = PAGE;
    for (address, data, size, rights) in pieces {
        out.extend(1u32.to_le_bytes());
        out.extend(rights.to_le_bytes());
        for n in [at, *address, *address, data.len(), *size, PAGE] {
            out.extend((n as u64).to_le_bytes());
        }
        at += data.len().next_multiple_of(PAGE);
    }
    for (_, data, ..) in pieces {
        out.resize(out.len().next_multiple_of(PAGE), 0);
        out.extend_from_slice(data);
    }
    out
}

/// The app starts without a file, and nobody presses anything: `numbers` are the pictures to be kept.
pub fn run(parts: &Parts, plan: &Plan, numbers: &[u32]) -> Result<Ran> {
    let most = numbers.iter().copied().max().unwrap_or(1);
    if most > MOST || numbers.contains(&0) {
        return Err(format!("only pictures 1 to {MOST}").into());
    }
    if parts.makes_code {
        return Err("one that makes code of its own can't be tried here".into());
    }
    let options = About::read(parts.about).map(|a| a.options.iter().map(|o| o.standard).collect()).unwrap_or_default();
    let name = parts.name.to_lowercase();
    let start = Start { system: &name, name: "", disks: Vec::new(), first: 0, options, roms: Vec::new(), state: None, changes: None, words: "" };
    let kept = |n: u32| if numbers.contains(&n) { PICTURE } else { 0 };
    let mut asks = vec![(Ask::Load(start), 0, 0)];
    asks.extend((1..=most).map(|n| {
        let side = n as usize & 1;
        (Ask::Picture { input: Default::default(), rate: 48_000, drive_sound: 0, side, told: None }, BASE + PICTURES + side * PICTURE, kept(n))
    }));
    let mut stub: Vec<u8> = STUB.iter().flat_map(|(word, _)| word.to_le_bytes()).collect();
    let first = AT + stub.len() + STATE;
    for n in [STACK.end, BASE + parts.entry, first, 0, 0, 0] {
        stub.extend((n as u64).to_le_bytes());
    }
    for (ask, memory, len) in &asks {
        let mut bytes = Vec::new();
        ask.put(&mut bytes);
        for n in [bytes.len(), *memory, *len] {
            stub.extend((n as u64).to_le_bytes());
        }
        stub.extend(bytes);
        stub.resize(stub.len().next_multiple_of(8), 0);
    }
    stub.extend([0; 24]);
    if stub.len() > BASE - AT {
        return Err("too many pictures".into());
    }
    let code = turned(parts.code);
    let constants = BASE + plan.code * BLOCK;
    let data = BASE + plan.data;
    let mut pieces = vec![(STACK.start, &[][..], STACK.len(), 6), (AT, &stub[..], stub.len(), 7), (BASE, &code[..], code.len(), 5)];
    if !parts.constants.is_empty() {
        pieces.push((constants, parts.constants, parts.constants.len(), 4));
    }
    pieces.push((data, parts.data, BASE + ROOM - data, 6));
    let file = std::env::temp_dir().join(format!("flyback-app-{}.elf", std::process::id()));
    std::fs::write(&file, linux(AT, &pieces))?;
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
    let said = listen(Command::new(QEMU).args(["-cpu", "cortex-a72"]).arg(&file));
    let _ = std::fs::remove_file(&file);
    hear(&said?, &asks.iter().map(|a| a.2).collect::<Vec<_>>())
}

/// All that it writes, unless it takes too long.
fn listen(program: &mut Command) -> Result<(Vec<u8>, std::process::ExitStatus)> {
    let mut child = program.stdin(Stdio::null()).stdout(Stdio::piped()).spawn()?;
    let mut out = child.stdout.take().ok_or("no way to hear it")?;
    let (tell, hear) = channel();
    std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = out.read_to_end(&mut all);
        tell.send(all)
    });
    let all = hear.recv_timeout(LONGEST);
    if all.is_err() {
        child.kill()?;
    }
    let status = child.wait()?;
    Ok((all.map_err(|_| "it takes too long")?, status))
}

fn hear((said, status): &(Vec<u8>, std::process::ExitStatus), memories: &[usize]) -> Result<Ran> {
    let mut ran = Ran { pictures: Vec::new(), count: 0, waits: false, over: false };
    let mut rest = &said[..];
    for (i, memory) in memories.iter().enumerate() {
        let where_it_was = || if i == 0 { "at its start".to_string() } else { format!("in picture {i}") };
        let Some(len) = rest.split_off(..8).and_then(|n| n.try_into().ok()).map(u64::from_le_bytes) else {
            return Err(match status.code() {
                Some(4) => "it draws with the graphics chip, which isn't here".into(),
                _ => format!("Flyback would end it {}: a fault, as reading or writing where nothing is ({status})", where_it_was()).into(),
            });
        };
        if len == u64::MAX {
            return Err(format!("it gave up {}: {}", where_it_was(), String::from_utf8_lossy(rest)).into());
        }
        let (Some(answer), Some(memory)) = (rest.split_off(..len as usize), rest.split_off(..*memory)) else { return Err("its answer isn't whole".into()) };
        let report: Report = Bytes::new(answer).whole().ok_or("Flyback doesn't understand its answer")?;
        report.done.map_err(|why| format!("it doesn't start: {why:?}"))?;
        let Some(video) = report.video else { return Err("it has no picture".into()) };
        ran.count += report.count;
        ran.waits |= report.wish.is_some();
        if !memory.is_empty() {
            let pixels = memory.as_chunks().0.iter().take(video.width * video.height).map(|p| u32::from_le_bytes(*p) & 0xFF_FFFF);
            ran.pictures.push((i as u32, video.width, pixels.collect()));
        }
        if let Some(why) = report.facts.failed {
            return Err(format!("it says {}: {why}", where_it_was()).into());
        }
        if report.facts.over {
            ran.over = true;
            break;
        }
    }
    Ok(ran)
}
