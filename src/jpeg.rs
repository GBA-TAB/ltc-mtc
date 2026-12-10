//! A small baseline JPEG encoder (YCbCr 4:4:4, the standard tables) for the Stream Deck's key
//! images, which are tiny (72 to 120 pixels square). No dependency, so the Pi builds offline.

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57,
    50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

const Q_LUMA: [u8; 64] = [
    16, 11, 10, 16, 24, 40, 51, 61, 12, 12, 14, 19, 26, 58, 60, 55, 14, 13, 16, 24, 40, 57, 69, 56, 14, 17, 22, 29, 51, 87, 80, 62, 18, 22,
    37, 56, 68, 109, 103, 77, 24, 35, 55, 64, 81, 104, 113, 92, 49, 64, 78, 87, 103, 121, 120, 101, 72, 92, 95, 98, 112, 100, 103, 99,
];

const Q_CHROMA: [u8; 64] = [
    17, 18, 24, 47, 99, 99, 99, 99, 18, 21, 26, 66, 99, 99, 99, 99, 24, 26, 56, 99, 99, 99, 99, 99, 47, 66, 99, 99, 99, 99, 99, 99, 99, 99,
    99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
];

const DC_LUMA_BITS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];
const DC_CHROMA_BITS: [u8; 16] = [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0];
const DC_VALS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const AC_LUMA_BITS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 0x7d];
const AC_LUMA_VALS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14, 0x32, 0x81, 0x91,
    0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a,
    0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53,
    0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79,
    0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5,
    0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9,
    0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2,
    0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

const AC_CHROMA_BITS: [u8; 16] = [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 0x77];
const AC_CHROMA_VALS: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32, 0x81, 0x08, 0x14,
    0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16, 0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17,
    0x18, 0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a,
    0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78,
    0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3,
    0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7,
    0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf2,
    0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

/// Code and length per symbol, from the counts per length and the symbols (canonical codes).
fn codes(bits: &[u8; 16], vals: &[u8]) -> [(u16, u8); 256] {
    let mut t = [(0u16, 0u8); 256];
    let (mut code, mut k) = (0u16, 0);
    for (len, &n) in bits.iter().enumerate() {
        for _ in 0..n {
            t[vals[k] as usize] = (code, len as u8 + 1);
            code += 1;
            k += 1;
        }
        code <<= 1;
    }
    t
}

struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, code: u16, len: u8) {
        self.acc = (self.acc << len) | u32::from(code);
        self.n += u32::from(len);
        while self.n >= 8 {
            let b = (self.acc >> (self.n - 8)) as u8;
            self.out.push(b);
            if b == 0xFF {
                self.out.push(0); // byte stuffing
            }
            self.n -= 8;
        }
        self.acc &= (1 << self.n) - 1;
    }

    fn flush(&mut self) {
        if self.n > 0 {
            let pad = 8 - self.n as u8;
            self.put((1 << pad) - 1, pad);
        }
    }
}

/// Bit count of a coefficient and the bits that represent it.
fn magnitude(v: i32) -> (u8, u16) {
    let a = v.unsigned_abs();
    let size = 32 - a.leading_zeros();
    let bits = if v < 0 { (v - 1) as u32 & ((1 << size) - 1) } else { a };
    (size as u8, bits as u16)
}

fn quant_table(base: &[u8; 64], quality: u32) -> [u8; 64] {
    let q = quality.clamp(1, 100);
    let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let mut t = [0u8; 64];
    for i in 0..64 {
        t[i] = ((u32::from(base[i]) * scale + 50) / 100).clamp(1, 255) as u8;
    }
    t
}

struct Tables {
    cos: [[f32; 8]; 8],
}

impl Tables {
    fn new() -> Tables {
        let mut cos = [[0f32; 8]; 8];
        for (x, row) in cos.iter_mut().enumerate() {
            for (u, c) in row.iter_mut().enumerate() {
                *c = (((2 * x + 1) as f32) * u as f32 * std::f32::consts::PI / 16.0).cos();
            }
        }
        Tables { cos }
    }

    /// Forward DCT of a level-shifted 8x8 block, quantized, in natural order.
    fn dct(&self, block: &[f32; 64], q: &[u8; 64]) -> [i32; 64] {
        let mut tmp = [0f32; 64];
        for y in 0..8 {
            for u in 0..8 {
                tmp[y * 8 + u] = (0..8).map(|x| block[y * 8 + x] * self.cos[x][u]).sum();
            }
        }
        let mut out = [0i32; 64];
        for v in 0..8 {
            for u in 0..8 {
                let s: f32 = (0..8).map(|y| tmp[y * 8 + u] * self.cos[y][v]).sum();
                let cu = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                let cv = if v == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                let f = 0.25 * cu * cv * s;
                out[v * 8 + u] = (f / f32::from(q[v * 8 + u])).round() as i32;
            }
        }
        out
    }
}

/// Encodes `rgb` (width x height, 3 bytes per pixel, rows from the top) as a JPEG file.
pub fn encode(rgb: &[u8], width: usize, height: usize, quality: u32) -> Vec<u8> {
    assert_eq!(rgb.len(), width * height * 3);
    let ql = quant_table(&Q_LUMA, quality);
    let qc = quant_table(&Q_CHROMA, quality);
    let mut o = vec![0xFF, 0xD8];
    o.extend_from_slice(&[0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0]);
    o.extend_from_slice(&[0xFF, 0xDB, 0, 132, 0]);
    o.extend(ZIGZAG.iter().map(|&i| ql[i]));
    o.push(1);
    o.extend(ZIGZAG.iter().map(|&i| qc[i]));
    let (w, h) = (width as u16, height as u16);
    o.extend_from_slice(&[0xFF, 0xC0, 0, 17, 8, (h >> 8) as u8, h as u8, (w >> 8) as u8, w as u8, 3]);
    o.extend_from_slice(&[1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);
    let tables: [(u8, &[u8; 16], &[u8]); 4] =
        [(0x00, &DC_LUMA_BITS, &DC_VALS), (0x10, &AC_LUMA_BITS, &AC_LUMA_VALS), (0x01, &DC_CHROMA_BITS, &DC_VALS), (0x11, &AC_CHROMA_BITS, &AC_CHROMA_VALS)];
    let len: usize = 2 + tables.iter().map(|(_, _, v)| 17 + v.len()).sum::<usize>();
    o.extend_from_slice(&[0xFF, 0xC4, (len >> 8) as u8, len as u8]);
    for (class, bits, vals) in tables {
        o.push(class);
        o.extend_from_slice(bits);
        o.extend_from_slice(vals);
    }
    o.extend_from_slice(&[0xFF, 0xDA, 0, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let dc = [codes(&DC_LUMA_BITS, &DC_VALS), codes(&DC_CHROMA_BITS, &DC_VALS)];
    let ac = [codes(&AC_LUMA_BITS, &AC_LUMA_VALS), codes(&AC_CHROMA_BITS, &AC_CHROMA_VALS)];
    let t = Tables::new();
    let mut bits = Bits { out: o, acc: 0, n: 0 };
    let mut pred = [0i32; 3];
    let mut blocks = [[0f32; 64]; 3];
    for by in (0..height).step_by(8) {
        for bx in (0..width).step_by(8) {
            for y in 0..8 {
                for x in 0..8 {
                    // Edge pixels repeat past the image (sizes that are not multiples of 8).
                    let (px, py) = ((bx + x).min(width - 1), (by + y).min(height - 1));
                    let p = &rgb[(py * width + px) * 3..][..3];
                    let (r, g, b) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
                    blocks[0][y * 8 + x] = 0.299 * r + 0.587 * g + 0.114 * b - 128.0;
                    blocks[1][y * 8 + x] = -0.168_736 * r - 0.331_264 * g + 0.5 * b;
                    blocks[2][y * 8 + x] = 0.5 * r - 0.418_688 * g - 0.081_312 * b;
                }
            }
            for c in 0..3 {
                let k = usize::from(c > 0);
                let coef = t.dct(&blocks[c], if k == 0 { &ql } else { &qc });
                let diff = coef[0] - pred[c];
                pred[c] = coef[0];
                let (size, v) = magnitude(diff);
                let (code, len) = dc[k][size as usize];
                bits.put(code, len);
                if size > 0 {
                    bits.put(v, size);
                }
                let mut run = 0;
                for &zi in &ZIGZAG[1..] {
                    let a = coef[zi];
                    if a == 0 {
                        run += 1;
                        continue;
                    }
                    while run > 15 {
                        let (code, len) = ac[k][0xF0];
                        bits.put(code, len);
                        run -= 16;
                    }
                    let (size, v) = magnitude(a);
                    let (code, len) = ac[k][(run << 4) | size as usize];
                    bits.put(code, len);
                    bits.put(v, size);
                    run = 0;
                }
                if run > 0 {
                    let (code, len) = ac[k][0x00];
                    bits.put(code, len);
                }
            }
        }
    }
    bits.flush();
    let mut o = bits.out;
    o.extend_from_slice(&[0xFF, 0xD9]);
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables() {
        assert_eq!(AC_LUMA_BITS.iter().map(|&b| usize::from(b)).sum::<usize>(), AC_LUMA_VALS.len());
        assert_eq!(AC_CHROMA_BITS.iter().map(|&b| usize::from(b)).sum::<usize>(), AC_CHROMA_VALS.len());
        assert_eq!(magnitude(0), (0, 0));
        assert_eq!(magnitude(5), (3, 5));
        assert_eq!(magnitude(-5), (3, 2));
        assert_eq!(magnitude(-1), (1, 0));
    }

    #[test]
    fn writes_a_file() {
        let (w, h) = (72, 72);
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                rgb[(y * w + x) * 3] = (x * 255 / w) as u8;
                rgb[(y * w + x) * 3 + 1] = (y * 255 / h) as u8;
                rgb[(y * w + x) * 3 + 2] = 128;
            }
        }
        let j = encode(&rgb, w, h, 90);
        assert_eq!(&j[..2], &[0xFF, 0xD8]);
        assert_eq!(&j[j.len() - 2..], &[0xFF, 0xD9]);
        if let Ok(dir) = std::env::var("LTC_MTC_TEST_OUT") {
            std::fs::write(format!("{dir}/gradient.jpg"), &j).unwrap();
        }
    }
}
