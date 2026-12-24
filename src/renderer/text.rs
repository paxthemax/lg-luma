//! Text runs: laid out once, kept as one small indexed mesh each, and found again by a hash of
//! what they say and how. Glyph outlines are kept too, so a new run mostly copies vertices.
use super::TextStyle;
use crate::{
    bidi::{is_rtl, visual_line},
    fast_hash::{FastHasher, HashMap},
    font::{self, Faces, Glyph, Outline, Outliner},
    small_str::SmallStr,
    vector::{Layout, Mesh},
};
use std::{borrow::Cow, hash::Hasher, time::Instant};

const GLYPH_BUDGET: usize = 2 * 1024 * 1024;
const GLYPH_LIMIT: usize = 4096;
const RUN_BUDGET: usize = 16 * 1024 * 1024;
const RUN_LIMIT: usize = 512;
/// GLES reserves index 0xffff, so one mesh holds at most this many vertices.
const MESH_VERTICES: usize = u16::MAX as usize;

/// Everything besides the text itself that shapes a run, as bits.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shape {
    /// Physical-pixel aligned size, tracking, line height, available width and height.
    layout: [u32; 5],
    weight: u16,
    align_right: bool,
    centered: bool,
    /// With an antialiasing fringe, for targets without multisampling.
    soft: bool,
}

/// How a run is laid out in `rect`, whose position does not matter.
#[derive(Clone, Copy)]
pub(super) struct Setting {
    pub style: TextStyle,
    pub size: f32,
    pub width: f32,
    pub height: f32,
    pub centered: bool,
    pub soft: bool,
}

impl Setting {
    fn shape(&self) -> Shape {
        Shape {
            layout: [
                self.size,
                self.style.tracking,
                self.style.line_height,
                self.width,
                self.height,
            ]
            .map(f32::to_bits),
            weight: self.style.weight,
            align_right: self.style.align_right,
            centered: self.centered,
            soft: self.soft,
        }
    }

    pub fn key(&self, text: &str) -> u64 {
        let shape = self.shape();
        let mut hasher = FastHasher::default();
        hasher.text(text);
        let [size, tracking, line, width, height] = shape.layout.map(u64::from);
        hasher.write_u64(size << 32 | tracking);
        hasher.write_u64(line << 32 | width);
        hasher.write_u64(
            height << 32
                | u64::from(shape.weight) << 3
                | u64::from(shape.align_right) << 2
                | u64::from(shape.centered) << 1
                | u64::from(shape.soft),
        );
        hasher.finish()
    }
}

pub(super) struct Run {
    text: SmallStr,
    shape: Shape,
    /// Left and right edge of the vertices, and the furthest a fringe reaches beyond them.
    pub extent: Option<[f32; 3]>,
    /// One, unless a very long text needs more than 16-bit indices reach.
    pub meshes: Box<[Mesh]>,
    pub missing: usize,
    pub failures: usize,
    frame: u64,
}

impl Run {
    fn bytes(&self) -> usize {
        self.meshes.iter().map(|mesh| mesh.bytes).sum()
    }
}

struct CachedGlyph {
    outline: Outline,
    frame: u64,
}

struct Placed {
    glyph: Glyph,
    x: f32,
    baseline: f32,
}

#[derive(Default)]
pub(super) struct TextCache {
    pub faces: Faces,
    outliner: Outliner,
    glyphs: HashMap<(Glyph, bool), CachedGlyph>,
    glyph_bytes: usize,
    runs: HashMap<u64, Run>,
    run_bytes: usize,
    /// Glyphs outlined this frame, and the milliseconds that took.
    pub outlined: usize,
    pub outline_ms: f64,
}

pub(super) struct CacheSize {
    pub glyphs: usize,
    pub glyph_bytes: usize,
    pub runs: usize,
    pub run_bytes: usize,
}

impl TextCache {
    pub fn new(faces: Faces) -> Self {
        Self {
            faces,
            ..Self::default()
        }
    }

    pub fn find(&self, key: u64, text: &str, setting: &Setting) -> Option<&Run> {
        self.runs
            .get(&key)
            .filter(|run| run.shape == setting.shape() && *run.text == *text)
    }

    /// A run already made this frame.
    pub fn run(&self, key: u64) -> Option<&Run> {
        self.runs.get(&key)
    }

    /// Lays the run out unless it is cached, and marks it used.
    pub fn prepare(&mut self, key: u64, text: &SmallStr, setting: &Setting, frame: u64) -> &Run {
        if self.find(key, text, setting).is_none() {
            let run = self.build(text, setting, frame);
            self.run_bytes += run.bytes();
            if let Some(replaced) = self.runs.insert(key, run) {
                self.run_bytes -= replaced.bytes();
            }
        }
        let run = self.runs.get_mut(&key).unwrap();
        run.frame = frame;
        run
    }

    /// Whether idle preparation may add runs without evicting ones it prepared earlier: a
    /// quarter of the cache stays free for what the next frames draw.
    pub fn has_room(&self) -> bool {
        self.runs.len() < RUN_LIMIT * 3 / 4 && self.run_bytes < RUN_BUDGET * 3 / 4
    }

    pub fn size(&self) -> CacheSize {
        CacheSize {
            glyphs: self.glyphs.len(),
            glyph_bytes: self.glyph_bytes,
            runs: self.runs.len(),
            run_bytes: self.run_bytes,
        }
    }

    /// Evicts what has gone unused the longest, never anything drawn in `frame`.
    pub fn trim(&mut self, frame: u64) {
        if self.glyph_bytes > GLYPH_BUDGET || self.glyphs.len() > GLYPH_LIMIT {
            let excess =
                |cache: &Self| cache.glyph_bytes > GLYPH_BUDGET || cache.glyphs.len() > GLYPH_LIMIT;
            let ages = self.glyphs.iter().map(|(key, glyph)| (glyph.frame, *key));
            for key in super::oldest(ages, frame) {
                if !excess(self) {
                    break;
                }
                if let Some(glyph) = self.glyphs.remove(&key) {
                    self.glyph_bytes -= glyph.outline.bytes();
                }
            }
        }
        if self.run_bytes > RUN_BUDGET || self.runs.len() > RUN_LIMIT {
            let ages = self.runs.iter().map(|(key, run)| (run.frame, *key));
            for key in super::oldest(ages, frame) {
                if self.run_bytes <= RUN_BUDGET && self.runs.len() <= RUN_LIMIT {
                    break;
                }
                if let Some(run) = self.runs.remove(&key) {
                    self.run_bytes -= run.bytes();
                }
            }
        }
    }

    /// Drops every glyph and every run not drawn in `frame`.
    pub fn release(&mut self, frame: u64) {
        self.glyphs = HashMap::default();
        self.glyph_bytes = 0;
        self.runs.retain(|_, run| run.frame == frame);
        self.runs.shrink_to_fit();
        self.run_bytes = self.runs.values().map(Run::bytes).sum();
        self.outliner = Outliner::default();
    }

    fn build(&mut self, text: &SmallStr, setting: &Setting, frame: u64) -> Run {
        let mut run = Run {
            text: text.clone(),
            shape: setting.shape(),
            extent: None,
            meshes: Box::default(),
            missing: 0,
            failures: 0,
            frame,
        };
        let Some(mut placed) = place(&self.faces, text, setting) else {
            run.failures = text.chars().count();
            return run;
        };
        // Outline what is new first. Then every buffer can be allocated at its final size.
        let (mut vertices, mut indices) = (0, 0);
        placed.retain(
            |placed| match self.outline(placed.glyph, setting.soft, frame) {
                Ok(outline) => {
                    vertices += outline.positions.len();
                    indices += outline.indices.len();
                    true
                }
                Err(error) => {
                    eprintln!("Luma glyph {}: {error}", placed.glyph.index);
                    run.failures += 1;
                    false
                }
            },
        );
        run.missing = placed
            .iter()
            .filter(|placed| placed.glyph.index == 0)
            .count();
        let mut meshes = Vec::new();
        let mut rest = &placed[..];
        while vertices > 0 {
            let mut mesh = MeshBuilder::new(
                setting,
                vertices.min(MESH_VERTICES),
                if vertices > MESH_VERTICES { 0 } else { indices },
            );
            let fits = rest
                .iter()
                .position(|placed| {
                    !mesh.add(placed, &self.glyphs[&(placed.glyph, setting.soft)].outline)
                })
                .unwrap_or(rest.len());
            vertices -= mesh.count;
            rest = &rest[fits..];
            run.extent = match (run.extent, mesh.extent) {
                (Some(a), Some(b)) => Some([a[0].min(b[0]), a[1].max(b[1]), a[2].max(b[2])]),
                (a, b) => a.or(b),
            };
            meshes.push(mesh.upload());
        }
        run.meshes = meshes.into();
        run
    }

    fn outline(&mut self, glyph: Glyph, soft: bool, frame: u64) -> Result<&Outline, String> {
        let key = (glyph, soft);
        if !self.glyphs.contains_key(&key) {
            let started = Instant::now();
            let font = self.faces.get(glyph.face).ok_or("Face is unavailable")?;
            let outline = self.outliner.outline(font, glyph.index, soft)?;
            self.glyph_bytes += outline.bytes();
            self.glyphs.insert(key, CachedGlyph { outline, frame });
            self.outlined += 1;
            self.outline_ms += started.elapsed().as_secs_f64() * 1000.;
        }
        let glyph = self.glyphs.get_mut(&key).unwrap();
        glyph.frame = frame;
        Ok(&glyph.outline)
    }
}

struct MeshBuilder {
    layout: Layout,
    size: f32,
    vertices: Vec<f32>,
    indices: Vec<u16>,
    count: usize,
    extent: Option<[f32; 3]>,
}

impl MeshBuilder {
    fn new(setting: &Setting, vertices: usize, indices: usize) -> Self {
        let layout = if setting.soft {
            Layout::SoftText
        } else {
            Layout::Text
        };
        Self {
            layout,
            size: setting.size,
            vertices: Vec::with_capacity(vertices * layout.stride() / size_of::<f32>()),
            indices: Vec::with_capacity(indices),
            count: 0,
            extent: None,
        }
    }

    /// False when the glyph no longer fits this mesh's indices.
    fn add(&mut self, placed: &Placed, outline: &Outline) -> bool {
        let base = self.count;
        self.count += outline.positions.len();
        if self.count > MESH_VERTICES {
            self.count = base;
            return false;
        }
        if outline.positions.is_empty() {
            return true;
        }
        for (i, &[x, y]) in outline.positions.iter().enumerate() {
            let vertex = [x * self.size, y * self.size, placed.x, placed.baseline];
            self.vertices.extend_from_slice(&vertex);
            if let Some(&[x, y]) = outline.offsets.get(i) {
                let coverage = f32::from(u8::from(i < usize::from(outline.solid)));
                self.vertices.extend_from_slice(&[x, y, coverage]);
            }
        }
        let base = base as u16;
        self.indices
            .extend(outline.indices.iter().map(|index| base + index));
        let left = outline.left * self.size + placed.x;
        let right = outline.right * self.size + placed.x;
        self.extent = Some(match self.extent {
            Some([l, r, o]) => [l.min(left), r.max(right), o.max(outline.overhang)],
            None => [left, right, outline.overhang],
        });
        true
    }

    fn upload(self) -> Mesh {
        let vertices = super::bytes_of(&self.vertices);
        Mesh::upload(self.layout, vertices, super::bytes_of(&self.indices))
    }
}

/// Wraps the text into lines and positions each glyph. None without a usable face.
fn place(faces: &Faces, text: &str, setting: &Setting) -> Option<Vec<Placed>> {
    let Setting { style, size, .. } = *setting;
    let (_, font) = faces.glyph(' ', style.weight)?;
    let line_height = size * style.line_height;
    let main_baseline = font::baseline(font, size, line_height);
    let tracking = style.tracking * size;
    let advance = |c| {
        faces.glyph(c, style.weight).map_or(0., |(glyph, font)| {
            font.advance(glyph.index) * size / font.units_per_em() + tracking
        })
    };
    let mut lines: Vec<&str> = Vec::new();
    // The current line is text[start..end]; both only ever move forward.
    let (mut start, mut end, mut width) = (0, 0, 0.);
    // Word wrapping, with character fallback for a title wider than the tile.
    for word in text.split_inclusive(char::is_whitespace) {
        let word_width: f32 = word
            .chars()
            .map(|c| if c == '\n' { 0. } else { advance(c) })
            .sum();
        if width > 0. && width + word_width > setting.width {
            lines.push(&text[start..end]);
            (start, width) = (end, 0.);
        }
        for c in word.chars() {
            if c == '\n' {
                lines.push(&text[start..end]);
                end += 1;
                (start, width) = (end, 0.);
                continue;
            }
            let w = advance(c);
            if width > 0. && width + w > setting.width {
                lines.push(&text[start..end]);
                (start, width) = (end, 0.);
            }
            end += c.len_utf8();
            width += w;
        }
    }
    if end > start {
        lines.push(&text[start..end]);
    }
    // Hebrew wraps in logical order, then each line is drawn in visual order. Alignment
    // follows the layout (see Scene::mirror), not the text.
    let rtl = is_rtl(text);
    let mut placed = Vec::with_capacity(text.len());
    for (index, line) in lines.into_iter().enumerate() {
        let top = index as f32 * line_height;
        if index > 0 && top + line_height > setting.height + 1. {
            break;
        }
        let line = line.trim_end();
        let line = if rtl {
            Cow::Owned(visual_line(line))
        } else {
            Cow::Borrowed(line)
        };
        let width: f32 = line.chars().map(advance).sum();
        let mut x = if style.align_right {
            setting.width - width
        } else if setting.centered {
            (setting.width - width) / 2.
        } else {
            0.
        };
        for c in line.chars() {
            let (glyph, face) = faces.glyph(c, style.weight)?;
            let baseline = if std::ptr::eq(face, font) {
                main_baseline
            } else {
                font::baseline(face, size, line_height)
            };
            // Whitespace takes room but has nothing to draw, not even as a missing glyph.
            if !(c.is_whitespace() && glyph.index == 0) {
                placed.push(Placed {
                    glyph,
                    x,
                    baseline: top + baseline,
                });
            }
            x += advance(c);
        }
    }
    Some(placed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(width: f32) -> Setting {
        Setting {
            style: TextStyle::new(20.),
            size: 20.,
            width,
            height: 60.,
            centered: false,
            soft: false,
        }
    }

    #[test]
    fn keys_tell_apart_every_part_of_a_setting() {
        let base = setting(100.);
        let mut keys = vec![base.key("Home"), base.key("Hom"), base.key("")];
        let changes: [fn(&mut Setting); 9] = [
            |s| s.size = 21.,
            |s| s.width = 101.,
            |s| s.height = 61.,
            |s| s.centered = true,
            |s| s.soft = true,
            |s| s.style.weight = 500,
            |s| s.style.tracking = 0.1,
            |s| s.style.line_height = 1.3,
            |s| s.style.align_right = true,
        ];
        for change in changes {
            let mut changed = base;
            change(&mut changed);
            keys.push(changed.key("Home"));
        }
        let distinct: std::collections::HashSet<_> = keys.iter().collect();
        assert_eq!(distinct.len(), keys.len());
        assert_eq!(base.key("Home"), setting(100.).key("Home"));
    }
}
