//! All jobs as one packed piece: those of one effect differ in little between the sizes of a screen, so a quarter of them is left.

const NAMES: [&str; 4] = ["tube", "monitor", "scanlines", "soft"];
const LINES: [u32; 3] = [480, 576, 720];

fn main() {
    println!("cargo:rerun-if-changed=jobs");
    let all: Vec<Vec<u8>> = NAMES.iter().flat_map(|name| LINES.map(|lines| format!("jobs/{name}-{lines}.job"))).map(|path| std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))).collect();
    let mut whole: Vec<u8> = all.iter().flat_map(|job| (job.len() as u32).to_le_bytes()).collect();
    whole.extend(all.concat());
    std::fs::write(format!("{}/jobs", std::env::var("OUT_DIR").unwrap()), miniz_oxide::deflate::compress_to_vec(&whole, 10)).unwrap();
    println!("cargo:rustc-env=JOBS_SIZE={}", whole.len());
}
