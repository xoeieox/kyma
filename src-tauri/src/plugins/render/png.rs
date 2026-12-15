//! A small deterministic PNG for the stub backend: colour blocks drawn from
//! a hash, so two renders of the same request are byte-equal and two of
//! different requests almost never are. Stored deflate, no compression.

fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, t) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
        *t = c;
    }
    let mut c = 0xFFFF_FFFFu32;
    for b in data {
        c = table[((c ^ *b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for d in data {
        a = (a + *d as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], body: &[u8]) {
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    let mut c = kind.to_vec();
    c.extend_from_slice(body);
    out.extend_from_slice(&c);
    out.extend_from_slice(&crc32(&c).to_be_bytes());
}

/// `w` x `h` RGB, a head-and-shoulders block figure over a coloured ground,
/// every colour taken from `seed` (32 bytes of a hash).
pub fn stub_portrait(seed: &[u8; 32], w: u32, h: u32) -> Vec<u8> {
    let col = |i: usize| [seed[i * 3], seed[i * 3 + 1], seed[i * 3 + 2]];
    let (ground, skin, cloth, mark) = (col(0), col(1), col(2), col(3));
    let mut raw = Vec::with_capacity(((w * 3 + 1) * h) as usize);
    for y in 0..h {
        raw.push(0u8);
        for x in 0..w {
            let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
            // Head: an ellipse; shoulders: a wide block at the bottom.
            let head = ((fx - 0.5) / 0.22).powi(2) + ((fy - 0.36) / 0.2).powi(2) <= 1.0;
            let shoulders = fy > 0.62 && (fx - 0.5).abs() < 0.2 + (fy - 0.62) * 0.9;
            let stripe = (x / 4 + y / 4) % 7 == 0 && (head || shoulders);
            let px = if stripe {
                mark
            } else if head {
                skin
            } else if shoulders {
                cloth
            } else {
                ground
            };
            raw.extend_from_slice(&px);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut chunks = raw.chunks(65535).peekable();
    while let Some(c) = chunks.next() {
        z.push(if chunks.peek().is_none() { 1 } else { 0 });
        z.extend_from_slice(&(c.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(c.len() as u16)).to_le_bytes());
        z.extend_from_slice(c);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}
