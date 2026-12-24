//! Converts a static TrueType face. Runs on the build host (and in tests), never on a TV.
use super::*;
use ttf_parser::{Face, GlyphId, OutlineBuilder};

/// An outline as drawn, to compare what the reader replays with what the face draws.
#[derive(Default, PartialEq)]
struct Drawing(Vec<Segment>);

#[derive(Clone, Copy, PartialEq)]
enum Segment {
    Move([f32; 2]),
    Line([f32; 2]),
    Quad([f32; 2], [f32; 2]),
    Cubic,
    Close,
}

impl Pen for Drawing {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.push(Segment::Move([x, y]));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.push(Segment::Line([x, y]));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.push(Segment::Quad([x1, y1], [x, y]));
    }
    fn close(&mut self) {
        self.0.push(Segment::Close);
    }
}

impl OutlineBuilder for Drawing {
    fn move_to(&mut self, x: f32, y: f32) {
        Pen::move_to(self, x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        Pen::line_to(self, x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        Pen::quad_to(self, x1, y1, x, y);
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.0.push(Segment::Cubic);
    }
    fn close(&mut self) {
        Pen::close(self);
    }
}

fn varint(out: &mut Vec<u8>, mut value: u32) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

type Point = ([f32; 2], bool);

/// Leaves out on-curve points halfway between two control points. True when that includes
/// the first one.
fn omit_middles(points: &mut Vec<Point>) -> bool {
    let all = points.clone();
    let implied = |i: usize| {
        let (previous, next) = (
            all[(i + all.len() - 1) % all.len()],
            all[(i + 1) % all.len()],
        );
        let ((point, on), (a, false), (b, false)) = (all[i], previous, next) else {
            return false;
        };
        on && all.len() > 2 && point == [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.]
    };
    let mut index = 0;
    points.retain(|_| {
        index += 1;
        !implied(index - 1)
    });
    implied(0)
}

fn encode(drawing: &Drawing) -> Option<Vec<u8>> {
    let mut contours: Vec<Vec<Point>> = Vec::new();
    for segment in &drawing.0 {
        match *segment {
            Segment::Move(point) => contours.push(vec![(point, true)]),
            Segment::Line(point) => contours.last_mut()?.push((point, true)),
            Segment::Quad(control, point) => contours
                .last_mut()?
                .extend([(control, false), (point, true)]),
            // Contours return to their start explicitly; the reader adds that segment back.
            Segment::Close => {
                let contour = contours.last_mut()?;
                let end = contour.pop()?;
                if contour.first() != Some(&end) {
                    return None;
                }
            }
            Segment::Cubic => return None,
        }
    }
    let mut out = Vec::new();
    varint(&mut out, contours.len() as u32);
    let mut at = [0i32; 2];
    for mut points in contours {
        let between = omit_middles(&mut points);
        varint(&mut out, (points.len() as u32) << 1 | u32::from(between));
        for bits in points.chunks(8) {
            let on = bits.iter().enumerate();
            out.push(on.fold(0, |byte, (i, point)| byte | u8::from(point.1) << i));
        }
        for axis in 0..2 {
            for (point, _) in &points {
                let value = point[axis];
                if value.fract() != 0. || value.abs() > 1e6 {
                    return None;
                }
                let delta = value as i32 - at[axis];
                at[axis] = value as i32;
                varint(&mut out, ((delta << 1) ^ (delta >> 31)) as u32);
            }
        }
    }
    Some(out)
}

pub fn pack(ttf: &[u8]) -> Result<Vec<u8>, String> {
    let face = Face::parse(ttf, 0).map_err(|error| error.to_string())?;
    // The runtime applies no kerning. Fail the asset build rather than drop it silently.
    if face.tables().kern.is_some() {
        return Err("kerning tables are not supported".into());
    }
    let mut characters = std::collections::BTreeMap::new();
    let cmap = face.tables().cmap.ok_or("no character map")?;
    for table in cmap
        .subtables
        .into_iter()
        .filter(|table| table.is_unicode())
    {
        table.codepoints(|codepoint| {
            if let Some(character) = char::from_u32(codepoint)
                && let Some(glyph) = face.glyph_index(character).filter(|glyph| glyph.0 != 0)
            {
                characters.insert(character, glyph);
            }
        });
    }
    if characters.len() >= usize::from(u16::MAX) {
        return Err("too many characters".into());
    }
    let glyphs: Vec<GlyphId> = std::iter::once(GlyphId(0))
        .chain(characters.values().copied())
        .collect();
    let outlines = glyphs
        .iter()
        .map(|glyph| {
            let (mut drawing, mut replayed) = (Drawing::default(), Drawing::default());
            face.outline_glyph(*glyph, &mut drawing);
            encode(&drawing)
                .filter(|outline| replay(outline, &mut replayed).is_some() && replayed == drawing)
                .ok_or_else(|| format!("glyph {} cannot be stored exactly", glyph.0))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let advances: Vec<u16> = glyphs
        .iter()
        .map(|glyph| face.glyph_hor_advance(*glyph).unwrap_or(0))
        .collect();
    let characters: Vec<char> = characters.into_keys().collect();
    let line = [face.ascender(), face.descender()];
    assemble(face.units_per_em(), line, &characters, &advances, &outlines)
}

/// A face whose characters have these advances, in thousandths of an em, and nothing to draw.
/// For layout tests.
pub fn blank(advances: &std::collections::BTreeMap<char, u16>) -> Vec<u8> {
    let characters: Vec<char> = advances.keys().copied().collect();
    let advances: Vec<u16> = std::iter::once(0)
        .chain(advances.values().copied())
        .collect();
    let outlines = vec![vec![0]; advances.len()];
    assemble(1000, [800, -200], &characters, &advances, &outlines).unwrap()
}

/// `advances` and `outlines` start with .notdef.
fn assemble(
    units_per_em: u16,
    line: [i16; 2],
    characters: &[char],
    advances: &[u16],
    outlines: &[Vec<u8>],
) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let mut offsets = vec![0u32];
    for block in outlines.chunks(BLOCK_GLYPHS) {
        let mut plain = Vec::new();
        for outline in block {
            let length = u16::try_from(outline.len()).map_err(|_| "a glyph is too complex")?;
            plain.extend_from_slice(&length.to_le_bytes());
        }
        plain.extend(block.iter().flatten());
        let mut packed = Vec::with_capacity(zstd_safe::compress_bound(plain.len()));
        zstd_safe::compress(&mut packed, &plain, 19)
            .map_err(|code| zstd_safe::get_error_name(code).to_owned())?;
        data.append(&mut packed);
        offsets.push(u32::try_from(data.len()).map_err(|_| "font is too large")?);
    }
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&units_per_em.to_le_bytes());
    out.extend(line.iter().flat_map(|value| value.to_le_bytes()));
    out.extend_from_slice(&(BLOCK_GLYPHS as u16).to_le_bytes());
    out.extend_from_slice(&(characters.len() as u32).to_le_bytes());
    out.extend_from_slice(&(offsets.len() as u32 - 1).to_le_bytes());
    out.extend(characters.iter().flat_map(|c| u32::from(*c).to_le_bytes()));
    out.extend(offsets.iter().flat_map(|offset| offset.to_le_bytes()));
    out.extend(advances.iter().flat_map(|advance| advance.to_le_bytes()));
    out.append(&mut data);
    Ok(out)
}
