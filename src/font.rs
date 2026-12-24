//! Luma's typefaces, mapped from glyph packs. Layout reads advances and the renderer reads
//! outlines from the same pages of the file cache; no face is ever loaded as a whole.
use crate::{bidi::is_hebrew, renderer::TextStyle};
use luma_glyph_pack::{Font, Pen};
use luma_vector_geometry::{
    Fringe, Shape, Tessellator, fringe,
    lyon_tessellation::{
        FillRule,
        math::point,
        path::{Path, path::Builder},
    },
};
use std::{cell::OnceCell, path::PathBuf, rc::Rc};

/// The weights Luma draws, in face order.
const WEIGHTS: [u16; 8] = [350, 400, 450, 500, 550, 600, 650, 800];
/// Fallbacks for scripts Inter lacks, each in regular and medium.
const FALLBACKS: [&str; 3] = ["cjk", "kr", "he"];
const FACES: usize = WEIGHTS.len() + 2 * FALLBACKS.len();

/// Flatten at subpixel precision for glyphs up to 256 physical px/em, covering the current
/// 1080p and 4K typography with the same geometry.
const TOLERANCE: f32 = 0.15 / 256.;

/// Noto Sans SC (font-cjk) has no Hangul syllables; these go to font-kr instead.
/// Keep in sync with is_hangul() in tools/font-weights.py, which builds font-kr.
fn is_hangul(c: char) -> bool {
    matches!(
        c,
        '\u{1100}'..='\u{11FF}'
            | '\u{3130}'..='\u{318F}'
            | '\u{A960}'..='\u{A97F}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{D7B0}'..='\u{D7FF}'
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct FaceId(u8);

impl FaceId {
    pub fn weight(weight: u16) -> Option<Self> {
        let index = WEIGHTS.iter().position(|known| *known == weight)?;
        Some(Self(index as u8))
    }

    fn fallback(c: char, weight: u16) -> Self {
        let family = if is_hangul(c) {
            1
        } else if is_hebrew(c) {
            2
        } else {
            0
        };
        Self((WEIGHTS.len() + 2 * family + usize::from(weight >= 500)) as u8)
    }

    fn file(self) -> String {
        let index = usize::from(self.0);
        match WEIGHTS.get(index) {
            Some(weight) => format!("font-{weight}.glyphs"),
            None => {
                let index = index - WEIGHTS.len();
                let weight = if index.is_multiple_of(2) { 400 } else { 500 };
                format!("font-{}-{weight}.glyphs", FALLBACKS[index / 2])
            }
        }
    }
}

/// A character resolved to the face that draws it. Glyph 0 is the face's "missing" box.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Glyph {
    pub face: FaceId,
    pub index: u16,
}

/// Faces open on first use, so Korean or Hebrew text never maps the larger Chinese font.
#[derive(Clone, Default)]
pub struct Faces(Option<Rc<Opened>>);

struct Opened {
    directory: PathBuf,
    faces: [OnceCell<Option<Font>>; FACES],
}

impl Faces {
    /// Opens the common face, to report missing assets at startup.
    pub fn open(directory: &std::path::Path) -> Result<Self, String> {
        let faces = Self(Some(Rc::new(Opened {
            directory: directory.into(),
            faces: Default::default(),
        })));
        FaceId::weight(400)
            .and_then(|face| faces.get(face))
            .map(|_| ())
            .ok_or("Native assets are missing. Run pnpm assets.")?;
        Ok(faces)
    }

    /// Faces for layout tests: one weight and its fallbacks, with these advances in
    /// thousandths of an em.
    #[cfg(test)]
    pub fn of_widths(weight: u16, widths: &[(char, u16)], fallback: &[(char, u16)]) -> Self {
        let font = |widths: &[(char, u16)]| {
            let pack = luma_glyph_pack::blank(&widths.iter().copied().collect());
            Some(Font::new(luma_glyph_pack::Bytes::Owned(pack)).unwrap())
        };
        let mut faces: [OnceCell<_>; FACES] = std::array::from_fn(|_| OnceCell::from(None));
        faces[usize::from(FaceId::weight(weight).unwrap().0)] = font(widths).into();
        for &(c, _) in fallback {
            faces[usize::from(FaceId::fallback(c, weight).0)] = font(fallback).into();
        }
        Self(Some(Rc::new(Opened {
            directory: PathBuf::new(),
            faces,
        })))
    }

    pub fn get(&self, face: FaceId) -> Option<&Font> {
        let opened = self.0.as_deref()?;
        opened.faces[usize::from(face.0)]
            .get_or_init(|| {
                let path = opened.directory.join(face.file());
                Font::open(&path)
                    .inspect_err(|error| {
                        eprintln!(
                            "Font {}: {error}. Regenerate native assets.",
                            path.display()
                        );
                    })
                    .ok()
            })
            .as_ref()
    }

    fn primary(&self, c: char, weight: u16) -> Option<(Glyph, &Font)> {
        let face = FaceId::weight(weight)?;
        let font = self.get(face)?;
        let index = font.glyph(c);
        Some((Glyph { face, index }, font))
    }

    /// The glyph to draw for a character, from the requested weight, else its script's
    /// fallback. Glyph 0, a box, stands for a character neither has.
    pub fn glyph(&self, c: char, weight: u16) -> Option<(Glyph, &Font)> {
        let primary = self.primary(c, weight)?;
        if primary.0.index != 0 || c.is_ascii_control() {
            return Some(primary);
        }
        let face = FaceId::fallback(c, weight);
        let Some(font) = self.get(face) else {
            return Some(primary);
        };
        let index = font.glyph(c);
        Some((Glyph { face, index }, font))
    }

    /// The advance of a character for layout, in em.
    pub fn advance(&self, c: char, weight: u16) -> f32 {
        let known = |(glyph, _): &(Glyph, &Font)| glyph.index != 0;
        self.primary(c, weight)
            .filter(known)
            .or_else(|| {
                let face = FaceId::fallback(c, weight);
                let font = self.get(face)?;
                let index = font.glyph(c);
                Some((Glyph { face, index }, font)).filter(known)
            })
            // Characters no face draws still take room.
            .map_or(if c == ' ' { 0.28 } else { 0.53 }, |(glyph, font)| {
                font.advance(glyph.index) / font.units_per_em()
            })
    }

    /// Width of one line of text, in logical pixels.
    pub fn width(&self, text: &str, style: TextStyle) -> f32 {
        text.chars()
            .map(|c| (self.advance(c, style.weight) + style.tracking) * style.size)
            .sum()
    }
}

/// Where a line's baseline sits below its top, for a face centred in the line height.
pub fn baseline(font: &Font, size: f32, line_height: f32) -> f32 {
    let scale = size / font.units_per_em();
    let (ascender, descender) = font.line();
    let (ascent, descent) = (ascender * scale, descender * scale);
    (line_height - ascent + descent) / 2. + ascent
}

/// One glyph's triangles in em, y down, sharing vertices. The first `solid` vertices lie on
/// the outline; a fringe adds outer vertices after them.
pub struct Outline {
    pub positions: Box<[[f32; 2]]>,
    /// Edge offsets in physical pixels, one per position. Empty without a fringe.
    pub offsets: Box<[[f32; 2]]>,
    pub solid: u16,
    pub indices: Box<[u16]>,
    /// Horizontal extent of the positions, and the largest horizontal offset.
    pub left: f32,
    pub right: f32,
    pub overhang: f32,
}

impl Outline {
    pub fn bytes(&self) -> usize {
        size_of::<Self>()
            + size_of_val(&*self.positions)
            + size_of_val(&*self.offsets)
            + size_of_val(&*self.indices)
    }

    fn new(shape: Shape, fringe: Option<Fringe>) -> Result<Self, String> {
        let corners = shape.triangles.len() * 3
            + fringe
                .as_ref()
                .map_or(0, |fringe| fringe.boundary.len() * 6);
        let mut positions = Vec::with_capacity(shape.points.len());
        let mut offsets = Vec::new();
        let mut indices = Vec::with_capacity(corners);
        // Only points some triangle uses: slivers without area were dropped.
        let mut inner = vec![u16::MAX; shape.points.len()];
        let mut add = |slots: &mut [u16], positions: &mut Vec<_>, index: u32, side: f32| {
            let slot = &mut slots[index as usize];
            if *slot == u16::MAX {
                *slot = u16::try_from(positions.len())
                    .ok()
                    .filter(|next| *next != u16::MAX)
                    .ok_or("Glyph exceeds its geometry budget")?;
                let point = shape.points[index as usize];
                positions.push([point.x, point.y]);
                if let Some(fringe) = &fringe {
                    offsets.push(fringe.offsets[index as usize].map(|value| value * side));
                }
            }
            Ok::<u16, String>(*slot)
        };
        for triangle in &shape.triangles {
            for &index in triangle {
                indices.push(add(&mut inner, &mut positions, index, -1.)?);
            }
        }
        let solid = positions.len() as u16;
        if let Some(fringe) = &fringe {
            let mut outer = vec![u16::MAX; shape.points.len()];
            for &(a, b) in &fringe.boundary {
                let ends = [a, b].map(|index| inner[index as usize]);
                let a = add(&mut outer, &mut positions, a, 1.)?;
                let b = add(&mut outer, &mut positions, b, 1.)?;
                indices.extend([ends[0], a, ends[1], ends[1], a, b]);
            }
        }
        let xs = || positions.iter().map(|position: &[f32; 2]| position[0]);
        Ok(Self {
            left: xs().fold(f32::INFINITY, f32::min),
            right: xs().fold(f32::NEG_INFINITY, f32::max),
            overhang: offsets
                .iter()
                .fold(0., |most, offset| offset[0].abs().max(most)),
            solid,
            offsets: offsets.into(),
            positions: positions.into(),
            indices: indices.into(),
        })
    }
}

/// Turns glyphs into triangles, reusing its buffers from one glyph to the next.
#[derive(Default)]
pub struct Outliner {
    tessellator: Tessellator,
    block: Vec<u8>,
}

impl Outliner {
    /// `soft` adds the antialiasing fringe that targets without multisampling need.
    pub fn outline(&mut self, font: &Font, glyph: u16, soft: bool) -> Result<Outline, String> {
        let mut pen = PathPen {
            builder: Path::builder(),
            scale: 1. / font.units_per_em(),
        };
        font.outline(glyph, &mut self.block, &mut pen)?;
        let path = pen.builder.build();
        let shape = self.tessellator.fill(&path, TOLERANCE, FillRule::NonZero)?;
        let edge = soft.then(|| fringe(&shape, &path, TOLERANCE, FillRule::NonZero));
        Outline::new(shape, edge)
    }
}

struct PathPen {
    builder: Builder,
    scale: f32,
}

impl Pen for PathPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.builder.begin(point(x * self.scale, -y * self.scale));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.builder.line_to(point(x * self.scale, -y * self.scale));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.builder.quadratic_bezier_to(
            point(x1 * self.scale, -y1 * self.scale),
            point(x * self.scale, -y * self.scale),
        );
    }
    fn close(&mut self) {
        self.builder.end(true);
    }
}
