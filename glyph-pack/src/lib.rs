//! A font reduced to what Luma draws: a character table, advances and outlines.
//!
//! A TrueType face has to be contiguous in memory to be parsed, so a compressed multi-megabyte face
//! used to be inflated whole to draw a handful of characters. Here the lookup tables are plain
//! arrays, read in place from a memory map, and outlines sit in small independent zstd blocks.
//! Drawing a character inflates its block (a few KB) into a reused buffer and nothing else.
//!
//! Layout, little endian:
//!
//! ```text
//! "LUMAGLY1"  u16 units_per_em  i16 ascender  i16 descender  u16 glyphs per block
//! u32 characters  u32 blocks
//! u32 character[characters]           sorted; glyph n + 1 draws character n, glyph 0 is .notdef
//! u32 block offset[blocks + 1]        from the start of the block data
//! u16 advance[characters + 1]         font units
//! block data                          each: u16 length[glyphs], then the glyphs' contours
//! ```
//!
//! A glyph is `varint contours`, then per contour `varint points << 1 | starts between points`,
//! one on-curve bit per point, all x deltas and all y deltas (zigzag varints, font units). As in
//! TrueType, an on-curve point halfway between two control points is left out and restored.
mod map;
#[cfg(feature = "writer")]
mod writer;

pub use map::Bytes;
#[cfg(feature = "writer")]
pub use writer::{blank, pack};

const MAGIC: &[u8; 8] = b"LUMAGLY1";
const HEADER: usize = 24;
const BLOCK_GLYPHS: usize = 32;
/// Far above any real block; keeps a damaged file from asking for memory.
const MAX_BLOCK: usize = 1 << 20;

/// Far above any real contour; bounds the work a damaged file can cause.
const MAX_POINTS: u32 = 1 << 14;

/// Receives an outline in font units, y up.
pub trait Pen {
    fn move_to(&mut self, x: f32, y: f32);
    fn line_to(&mut self, x: f32, y: f32);
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32);
    fn close(&mut self);
}

pub struct Font {
    bytes: Bytes,
    units_per_em: f32,
    ascender: i16,
    descender: i16,
    characters: usize,
    blocks: usize,
    /// The glyph drawing a space, when every printable ASCII character follows it.
    space: Option<u16>,
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

impl Font {
    pub fn open(path: &std::path::Path) -> Result<Self, String> {
        Bytes::map(path)
            .map_err(|error| error.to_string())
            .and_then(Self::new)
    }

    /// Checks every table bound once, so lookups need no further validation.
    pub fn new(bytes: Bytes) -> Result<Self, String> {
        let data: &[u8] = &bytes;
        if data.len() < HEADER || &data[..8] != MAGIC {
            return Err("not a glyph pack".into());
        }
        let units_per_em = u16_at(data, 8);
        let (characters, blocks) = (u32_at(data, 16) as usize, u32_at(data, 20) as usize);
        // Glyph numbers are u16; this also bounds the arithmetic below on 32-bit TVs.
        if units_per_em == 0
            || usize::from(u16_at(data, 14)) != BLOCK_GLYPHS
            || characters >= usize::from(u16::MAX)
            || blocks != (characters + 1).div_ceil(BLOCK_GLYPHS)
        {
            return Err("invalid glyph pack header".into());
        }
        let mut font = Self {
            space: None,
            units_per_em: f32::from(units_per_em),
            ascender: u16_at(data, 10) as i16,
            descender: u16_at(data, 12) as i16,
            characters,
            blocks,
            bytes,
        };
        let data: &[u8] = &font.bytes;
        let start = font.data_start();
        let end = |block: usize| u32_at(data, font.offsets_start() + 4 * block) as usize;
        if start > data.len()
            || end(0) != 0
            || (0..blocks).any(|block| end(block) > end(block + 1))
            || start.checked_add(end(blocks)) != Some(data.len())
        {
            return Err("truncated glyph pack".into());
        }
        let (space, tilde) = (font.search(' '), font.search('~'));
        font.space = (space != 0 && tilde.checked_sub(space) == Some(94)).then_some(space);
        Ok(font)
    }

    fn offsets_start(&self) -> usize {
        HEADER + 4 * self.characters
    }

    fn advances_start(&self) -> usize {
        self.offsets_start() + 4 * (self.blocks + 1)
    }

    fn data_start(&self) -> usize {
        self.advances_start() + 2 * (self.characters + 1)
    }

    /// The glyph drawing `character`, or 0 (.notdef) when the font lacks it.
    pub fn glyph(&self, character: char) -> u16 {
        match self.space {
            Some(space) if matches!(character, ' '..='~') => space + character as u16 - 32,
            _ => self.search(character),
        }
    }

    fn search(&self, character: char) -> u16 {
        let wanted = u32::from(character);
        let (mut low, mut high) = (0, self.characters);
        while low < high {
            let middle = (low + high) / 2;
            match u32_at(&self.bytes, HEADER + 4 * middle).cmp(&wanted) {
                std::cmp::Ordering::Equal => return middle as u16 + 1,
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
            }
        }
        0
    }

    /// The advance width of a glyph from [`glyph`](Self::glyph), in font units.
    pub fn advance(&self, glyph: u16) -> f32 {
        f32::from(u16_at(
            &self.bytes,
            self.advances_start() + 2 * usize::from(glyph),
        ))
    }

    pub fn units_per_em(&self) -> f32 {
        self.units_per_em
    }

    /// Ascender and descender in font units.
    pub fn line(&self) -> (f32, f32) {
        (f32::from(self.ascender), f32::from(self.descender))
    }

    pub fn characters(&self) -> impl Iterator<Item = char> + '_ {
        (0..self.characters).filter_map(|i| char::from_u32(u32_at(&self.bytes, HEADER + 4 * i)))
    }

    /// Replays a glyph's outline into `pen`. `scratch` holds the inflated block; reuse it
    /// between calls to avoid allocating.
    pub fn outline(
        &self,
        glyph: u16,
        scratch: &mut Vec<u8>,
        pen: &mut impl Pen,
    ) -> Result<(), String> {
        let glyph = usize::from(glyph);
        if glyph > self.characters {
            return Err("glyph out of range".into());
        }
        let (block, index) = (glyph / BLOCK_GLYPHS, glyph % BLOCK_GLYPHS);
        let glyphs = (self.characters + 1 - block * BLOCK_GLYPHS).min(BLOCK_GLYPHS);
        let offset = |block: usize| u32_at(&self.bytes, self.offsets_start() + 4 * block) as usize;
        let start = self.data_start();
        let packed = &self.bytes[start + offset(block)..start + offset(block + 1)];
        let size = zstd_safe::get_frame_content_size(packed)
            .ok()
            .flatten()
            .and_then(|size| usize::try_from(size).ok())
            .filter(|size| (2 * glyphs..=MAX_BLOCK).contains(size))
            .ok_or("invalid glyph block")?;
        scratch.clear();
        scratch.reserve(size);
        zstd_safe::decompress(scratch, packed)
            .map_err(|code| zstd_safe::get_error_name(code).to_owned())?;
        if scratch.len() != size {
            return Err("invalid glyph block".into());
        }
        let length = |i: usize| usize::from(u16_at(scratch, 2 * i));
        let start = 2 * glyphs + (0..index).map(length).sum::<usize>();
        scratch
            .get(start..start + length(index))
            .and_then(|commands| replay(commands, pen))
            .ok_or_else(|| "damaged glyph outline".into())
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let (first, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(*first)
    }

    fn varint(&mut self) -> Option<u32> {
        let mut value = 0;
        for shift in (0..32).step_by(7) {
            let byte = self.byte()?;
            value |= u32::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
        None
    }

    fn delta(&mut self) -> Option<i32> {
        let value = self.varint()?;
        Some((value >> 1) as i32 ^ -((value & 1) as i32))
    }
}

fn replay(glyph: &[u8], pen: &mut impl Pen) -> Option<()> {
    let middle = |a: [f32; 2], b: [f32; 2]| [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
    let mut reader = Reader(glyph);
    let mut at = [0i32; 2];
    for _ in 0..reader.varint()? {
        let header = reader.varint()?;
        let (count, between) = (header >> 1, header & 1 == 1);
        if count == 0 || count > MAX_POINTS {
            return None;
        }
        let flags = reader.0.get(..count.div_ceil(8) as usize)?;
        // Two cursors, one on the x deltas and one on the y deltas after them.
        let mut xs = Reader(&reader.0[flags.len()..]);
        let mut ys = Reader(xs.0);
        for _ in 0..count {
            ys.varint()?;
        }
        let on = |i: u32| flags[i as usize / 8] >> (i % 8) & 1 == 1;
        let point = |xs: &mut Reader, ys: &mut Reader, at: &mut [i32; 2]| {
            *at = [
                at[0].checked_add(xs.delta()?)?,
                at[1].checked_add(ys.delta()?)?,
            ];
            Some(at.map(|value| value as f32))
        };
        let first = point(&mut xs, &mut ys, &mut at)?;
        let (start, mut control) = if between {
            // The contour starts halfway between its last and first control points.
            let (mut xs, mut ys, mut end) = (Reader(xs.0), Reader(ys.0), at);
            let mut last = first;
            for _ in 1..count {
                last = point(&mut xs, &mut ys, &mut end)?;
            }
            (middle(last, first), Some(first))
        } else {
            (first, None)
        };
        pen.move_to(start[0], start[1]);
        for i in 1..count {
            let next = point(&mut xs, &mut ys, &mut at)?;
            control = match (control, on(i)) {
                (None, true) => {
                    pen.line_to(next[0], next[1]);
                    None
                }
                (Some(c), true) => {
                    pen.quad_to(c[0], c[1], next[0], next[1]);
                    None
                }
                (None, false) => Some(next),
                (Some(c), false) => {
                    let [x, y] = middle(c, next);
                    pen.quad_to(c[0], c[1], x, y);
                    Some(next)
                }
            };
        }
        match control {
            Some(c) => pen.quad_to(c[0], c[1], start[0], start[1]),
            None => pen.line_to(start[0], start[1]),
        }
        pen.close();
        reader = ys;
    }
    Some(())
}

#[cfg(all(test, feature = "writer"))]
mod tests;
