//! A .zip for tests, not in `mod.rs`: others use that without what packs.

pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let sum = |data: &[u8]| !data.iter().fold(!0u32, |c, b| (0..8).fold(c ^ *b as u32, |c, _| c >> 1 ^ 0xEDB8_8320 & (c & 1).wrapping_neg()));
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, data) in files {
        let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
        let mut head = vec![20, 0, 0, 0, 8, 0, 0, 0, 0, 0];
        [sum(data), packed.len() as u32, data.len() as u32, name.len() as u32].iter().for_each(|n| head.extend(n.to_le_bytes()));
        list.extend([&b"PK\x01\x02\x14\0"[..], &head, &[0; 10], &(out.len() as u32).to_le_bytes(), name.as_bytes()].concat());
        out.extend([&b"PK\x03\x04"[..], &head, name.as_bytes(), &packed].concat());
    }
    let (at, n) = (out.len() as u32, (files.len() as u16).to_le_bytes());
    out.extend([&list[..], b"PK\x05\x06\0\0\0\0", &n, &n, &(list.len() as u32).to_le_bytes(), &at.to_le_bytes(), &[0, 0]].concat());
    out
}
