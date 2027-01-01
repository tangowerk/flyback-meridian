//! Reads and changes the files in an image of a partition: `volume FILE sums` lists all with a sum of each, `volume FILE get PATH` prints one, `volume FILE work SEED` writes, moves and
//! removes some. For scripts/exfat-linux.py, which has Linux do the same.

use embedded_sdmmc::{Block, BlockCount, BlockDevice, BlockIdx};
use flyback_files::{Answer, Device, Files};
use flyback_home::{Kind, Zone};
use std::{fs::File, io::Error, os::unix::fs::FileExt, task::Poll};

struct Image(File);

impl BlockDevice for Image {
    type Error = Error;
    fn read(&self, blocks: &mut [Block], start: BlockIdx) -> Result<(), Error> {
        for (block, at) in blocks.iter_mut().zip(start.0..) {
            if at > 0 {
                self.0.read_exact_at(&mut block.contents, (at as u64 - 1) * 512)?;
                continue;
            }
            block.contents = [0; 512];
            block.contents[454] = 1;
            block.contents[458..462].copy_from_slice(&((self.0.metadata()?.len() / 512) as u32).to_le_bytes());
            block.contents[510..].copy_from_slice(&[0x55, 0xAA]);
        }
        Ok(())
    }
    fn write(&self, blocks: &[Block], start: BlockIdx) -> Result<(), Error> {
        blocks.iter().zip(start.0 as u64..).try_for_each(|(b, at)| self.0.write_all_at(&b.contents, (at - 1) * 512))
    }
    fn num_blocks(&self) -> Result<BlockCount, Error> {
        Ok(BlockCount(u32::MAX))
    }
}

impl Device for Image {
    fn reads(&self) -> usize {
        64
    }
    fn is_lazy(&self, _: usize) -> bool {
        true
    }
}

fn wait<T>(mut ask: impl FnMut() -> Answer<T, Error>) -> T {
    loop {
        if let Poll::Ready(done) = ask() {
            return done.unwrap_or_else(|e| panic!("{e:?}"));
        }
    }
}

fn sums(files: &mut Files<Image>, folder: &str) {
    for f in wait(|| files.list(if folder.is_empty() { "/" } else { folder })) {
        let path = format!("{folder}/{}", f.entry.name);
        if f.entry.kind == Kind::Folder {
            println!("{path}/");
            sums(files, &path);
            continue;
        }
        let (mut at, mut sum, mut buffer) = (0, 0xCBF2_9CE4_8422_2325u64, vec![0; 64 << 10]);
        loop {
            let n = wait(|| files.read(&path, at, &mut buffer));
            if n == 0 {
                break;
            }
            sum = buffer[..n].iter().fold(sum, |h, b| (h ^ *b as u64).wrapping_mul(0x0000_0100_0000_01B3));
            at += n as u64;
        }
        println!("{path} {} {} {sum:016x}", f.entry.size, f.entry.time);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut files = Files::new(Image(File::options().read(true).write(true).open(&args[1]).expect("an image")));
    let f = &mut files;
    f.set_time(1_798_471_502, Zone::Central);
    if args[2] == "get" {
        let mut data = vec![0; wait(|| f.find(&args[3])).entry.size as usize];
        let mut at = 0;
        while at < data.len() {
            at += wait(|| f.read(&args[3], at as u64, &mut data[at..]));
        }
        return std::io::Write::write_all(&mut std::io::stdout(), &data).expect("somebody who reads");
    }
    if args[2] == "work" {
        // What Linux has written, changed in every way.
        let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 + i / 251) as u8).collect();
        wait(|| f.make_folder("/Flyback"));
        for i in 0..200 {
            let path = format!("/Flyback/Größe {i} with a long name that needs some entries.d64");
            wait(|| f.write(&path, 0, &data[..i * 97]));
        }
        for i in 0..40 {
            wait(|| f.write("/Flyback/long.bin", i * 300_000, &data));
        }
        let size = wait(|| f.find("/linux/grows")).entry.size;
        wait(|| f.write("/linux/grows", size, &data));
        wait(|| f.patch("/linux/sparse", 3_000_000, b"here"));
        wait(|| f.write("/linux/shrinks", 12345, b"end"));
        for i in (0..300).step_by(3) {
            wait(|| f.rename(&format!("/linux/many/file {i}"), &format!("/linux/many/another name for number {i}")));
            wait(|| f.remove(&format!("/linux/many/file {}", i + 1)));
        }
        wait(|| f.rename("/linux/deep", "/Flyback/deep"));
        wait(|| f.replace("/linux/many/file 2", "/linux/many/file 5"));
        wait(|| f.settle());
        wait(|| f.tidy());
    }
    sums(f, "");
}
