//! Text on the Stream Deck keys: a bitmap font in several sizes (src/font.bin, made by
//! scripts/mkfont.py from DejaVu Sans Bold) and a small RGB image to draw into.

use std::collections::HashMap;
use std::sync::OnceLock;

const DATA: &[u8] = include_bytes!("font.bin");

struct Glyph {
    adv: i32,
    w: usize,
    h: usize,
    x: i32,
    y: i32,
    alpha: &'static [u8],
}

struct Size {
    line: i32,
    glyphs: HashMap<char, Glyph>,
}

impl Size {
    fn glyph(&self, c: char) -> Option<&Glyph> {
        self.glyphs.get(&c).or_else(|| self.glyphs.get(&'?'))
    }

    fn width(&self, s: &str) -> i32 {
        s.chars().filter_map(|c| self.glyph(c)).map(|g| g.adv).sum()
    }

    /// Splits `text` into lines no wider than `max_w`: at line breaks, then between words,
    /// and inside a word only if it does not fit on a line by itself (then the flag is true).
    fn wrap(&self, text: &str, max_w: i32) -> (Vec<String>, bool) {
        let mut lines = Vec::new();
        let mut broke = false;
        for para in text.split('\n') {
            let mut cur = String::new();
            for word in para.split(' ').filter(|w| !w.is_empty()) {
                let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
                if self.width(&cand) <= max_w {
                    cur = cand;
                    continue;
                }
                if !cur.is_empty() {
                    lines.push(std::mem::take(&mut cur));
                }
                broke |= self.width(word) > max_w;
                for c in word.chars() {
                    let mut next = cur.clone();
                    next.push(c);
                    if self.width(&next) > max_w && !cur.is_empty() {
                        lines.push(std::mem::replace(&mut cur, c.to_string()));
                    } else {
                        cur = next;
                    }
                }
            }
            lines.push(cur);
        }
        (lines, broke)
    }
}

fn sizes() -> &'static [Size] {
    static S: OnceLock<Vec<Size>> = OnceLock::new();
    S.get_or_init(|| {
        let d = DATA;
        assert_eq!(&d[..4], b"LMF1", "font.bin");
        let mut i = 5;
        let mut v = Vec::new();
        for _ in 0..d[4] {
            let line = i32::from(d[i + 1]);
            let n = u16::from_le_bytes([d[i + 2], d[i + 3]]);
            i += 4;
            let mut glyphs = HashMap::new();
            for _ in 0..n {
                let cp = u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
                let (adv, w, h) = (i32::from(d[i + 4]), usize::from(d[i + 5]), usize::from(d[i + 6]));
                let (x, y) = (i32::from(d[i + 7] as i8), i32::from(d[i + 8] as i8));
                i += 9;
                let alpha = &d[i..i + w * h];
                i += w * h;
                if let Some(c) = char::from_u32(cp) {
                    glyphs.insert(c, Glyph { adv, w, h, x, y, alpha });
                }
            }
            v.push(Size { line, glyphs });
        }
        v
    })
}

/// An RGB image, rows from the top.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

pub fn parse_color(c: &str) -> [u8; 3] {
    let v = u32::from_str_radix(c.trim_start_matches('#'), 16).unwrap_or(0);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

impl Image {
    pub fn new(w: usize, h: usize, bg: [u8; 3]) -> Image {
        Image { w, h, rgb: bg.repeat(w * h) }
    }

    fn blend(&mut self, x: i32, y: i32, c: [u8; 3], a: u8) {
        if x < 0 || y < 0 || x as usize >= self.w || y as usize >= self.h || a == 0 {
            return;
        }
        let p = &mut self.rgb[(y as usize * self.w + x as usize) * 3..][..3];
        let a = u32::from(a);
        for k in 0..3 {
            p[k] = ((u32::from(c[k]) * a + u32::from(p[k]) * (255 - a)) / 255) as u8;
        }
    }

    pub fn frame(&mut self, width: usize, c: [u8; 3]) {
        for y in 0..self.h {
            for x in 0..self.w {
                if x < width || y < width || x >= self.w - width || y >= self.h - width {
                    self.blend(x as i32, y as i32, c, 255);
                }
            }
        }
    }

    /// Draws `text` centred, in the largest size whose lines fit inside `margin`, breaking
    /// lines between words; inside words only if no size fits otherwise.
    pub fn text(&mut self, text: &str, color: [u8; 3], margin: usize) {
        let text = text.trim_matches('\n');
        if text.trim().is_empty() {
            return;
        }
        let (max_w, max_h) = ((self.w - 2 * margin) as i32, (self.h - 2 * margin) as i32);
        let all = sizes();
        let fits = |s: &Size, l: &[String]| l.len() as i32 * s.line <= max_h && l.iter().all(|t| s.width(t) <= max_w);
        let pick = |whole: bool| all.iter().rev().map(|s| (s, s.wrap(text, max_w))).find(|(s, (l, broke))| (!whole || !broke) && fits(s, l));
        let (size, (lines, _)) = pick(true).or_else(|| pick(false)).unwrap_or_else(|| (&all[0], all[0].wrap(text, max_w)));
        let mut y = (self.h as i32 - lines.len() as i32 * size.line) / 2;
        for l in &lines {
            let mut x = (self.w as i32 - size.width(l)) / 2;
            for c in l.chars() {
                let Some(g) = size.glyph(c) else { continue };
                for gy in 0..g.h {
                    for gx in 0..g.w {
                        self.blend(x + g.x + gx as i32, y + g.y + gy as i32, color, g.alpha[gy * g.w + gx]);
                    }
                }
                x += g.adv;
            }
            y += size.line;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_and_wraps() {
        let s = sizes();
        assert!(s.len() >= 5);
        let big = s.last().unwrap();
        assert_eq!(big.wrap("a b", 1000).0, vec!["a b"]);
        assert_eq!(big.wrap("GO\nnow", 1000).0, vec!["GO", "now"]);
        let w = big.width("AAAA");
        assert_eq!(big.wrap("AAAA AAAA", w + 2), (vec!["AAAA".to_string(), "AAAA".to_string()], false));
        assert!(big.wrap("AAAA", w - 2).1, "a word broken");
        let mut img = Image::new(72, 72, [0, 0, 0]);
        img.text("Act 2 Scene 1 Blackout", [255, 255, 255], 4);
        assert!(img.rgb.iter().any(|&v| v > 200), "something drawn");
        assert_eq!(parse_color("#ff8000"), [255, 128, 0]);
    }
}
