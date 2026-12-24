//! A small GLES2-compatible GPU painter. Rust owns vector glyphs and the draw list;
//! SDL only supplies the context. No browser, LVGL or Qt runtime.
use crate::{
    fast_hash::{FastHasher, HashMap},
    font::Faces,
    raster::{Size, Viewport},
    small_str::SmallStr,
    state::Rect,
    vector,
};
use gl::types::*;
use serde::Serialize;
use std::{
    ffi::{CStr, CString},
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

mod text;
use text::{Setting, TextCache};

pub type Color = [f32; 4];
pub const WHITE: Color = [0.96, 0.96, 0.96, 1.];
#[cfg(test)]
#[path = "font-size-tests.rs"]
mod font_size_tests;
const TEXTURE_BUDGET: usize = 48 * 1024 * 1024;
/// Precomputed shadow coverage: at most this many texels per shadow and in total.
const SHADOW_TEXELS: usize = 1024 * 1024;
const SHADOW_BUDGET: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug)]
pub struct TextStyle {
    pub size: f32,
    pub weight: u16,
    /// CSS letter-spacing in em, not pixels.
    pub tracking: f32,
    pub line_height: f32,
    pub align_right: bool,
}
impl TextStyle {
    pub const fn new(size: f32) -> Self {
        Self {
            size,
            weight: 400,
            tracking: 0.,
            line_height: 1.2,
            align_right: false,
        }
    }
    pub const fn weight(mut self, weight: u16) -> Self {
        self.weight = weight;
        self
    }
    pub const fn tracking(mut self, tracking: f32) -> Self {
        self.tracking = tracking;
        self
    }
    pub const fn leading(mut self, height: f32) -> Self {
        self.line_height = height;
        self
    }
    pub const fn right(mut self) -> Self {
        self.align_right = true;
        self
    }
}

/// Identifies what a scene would look like, so an unchanged scene need not be drawn again.
/// App artwork counts by identity: a changed icon is a new shared image.
pub fn fingerprint(commands: &[Draw]) -> u64 {
    use std::hash::Hasher;
    let mut hasher = FastHasher::default();
    for command in commands {
        let (tag, rect) = match command {
            Draw::Glass(rect, ..) => (0, Some(*rect)),
            Draw::Shape(rect, ..) => (1, Some(*rect)),
            Draw::RoundedGradient(rect, ..) => (2, Some(*rect)),
            Draw::Shadow(rect, ..) => (3, Some(*rect)),
            Draw::Text(_, rect, ..) => (4, Some(*rect)),
            Draw::Image(_, rect, ..) => (5, Some(*rect)),
            Draw::TintedImage(_, rect, ..) => (6, Some(*rect)),
            Draw::AppImage(_, rect, ..) => (7, Some(*rect)),
            Draw::Clip(rect) => (8, *rect),
            Draw::EdgeFade(_) => (9, None),
            Draw::Perspective(_) => (10, None),
        };
        hasher.write_u64(tag << 1 | u64::from(rect.is_some()));
        if let Some(rect) = rect {
            hasher.floats(&[rect.x, rect.y, rect.w, rect.h]);
        }
        match command {
            Draw::Glass(_, radius, color) => {
                hasher.floats(color);
                hasher.floats(&[*radius]);
            }
            Draw::Shape(_, radius, extra, color) | Draw::Shadow(_, radius, extra, color) => {
                hasher.floats(color);
                hasher.floats(&[*radius, *extra]);
            }
            Draw::RoundedGradient(_, radius, top, bottom) => {
                hasher.floats(top);
                hasher.floats(bottom);
                hasher.floats(&[*radius]);
            }
            Draw::Text(text, _, style, color, centered) => {
                hasher.text(text);
                hasher.floats(color);
                hasher.floats(&[style.size, style.tracking, style.line_height]);
                hasher.write_u64(
                    u64::from(style.weight) << 2
                        | u64::from(style.align_right) << 1
                        | u64::from(*centered),
                );
            }
            Draw::Image(path, _, radius, contain) => {
                hasher.text(path);
                hasher.floats(&[*radius, f32::from(u8::from(*contain))]);
            }
            Draw::TintedImage(path, _, radius, contain, tint) => {
                hasher.text(path);
                hasher.floats(tint);
                hasher.floats(&[*radius, f32::from(u8::from(*contain))]);
            }
            Draw::AppImage(image, _, radius, tint) => {
                hasher.write_usize(Arc::as_ptr(image) as usize);
                hasher.floats(tint);
                hasher.floats(&[*radius]);
            }
            Draw::Clip(_) => {}
            Draw::EdgeFade(fade) => {
                hasher.write_u64(fade.is_some().into());
                hasher.floats(&fade.unwrap_or_default());
            }
            Draw::Perspective(perspective) => hasher.floats(perspective),
        }
    }
    hasher.finish()
}

/// Keys not used in `frame`, the longest unused first.
fn oldest<K>(ages: impl Iterator<Item = (u64, K)>, frame: u64) -> Vec<K> {
    let mut old: Vec<_> = ages.filter(|(used, _)| *used != frame).collect();
    old.sort_unstable_by_key(|(used, _)| *used);
    old.into_iter().map(|(_, key)| key).collect()
}

/// Plain numbers as the bytes the GPU reads.
fn bytes_of<T: Copy>(values: &[T]) -> &[u8] {
    // SAFETY: only called with f32, u16 and PaintVertex (all f32) slices: no padding bytes.
    unsafe { std::slice::from_raw_parts(values.as_ptr().cast(), size_of_val(values)) }
}

#[derive(Clone)]
pub enum Draw {
    /// Shared, downsampled wallpaper backdrop; text/artwork remain separate sharp draws.
    Glass(Rect, f32, Color),
    Shape(Rect, f32, f32, Color),
    RoundedGradient(Rect, f32, Color, Color),
    Shadow(Rect, f32, f32, Color),
    Text(SmallStr, Rect, TextStyle, Color, bool),
    Image(SmallStr, Rect, f32, bool),
    TintedImage(SmallStr, Rect, f32, bool, Color),
    /// Installed icon and its backdrop, composited before opacity and edge fading.
    AppImage(Arc<crate::app_artwork::Artwork>, Rect, f32, Color),
    Clip(Option<Rect>),
    EdgeFade(Option<[f32; 4]>),
    Perspective([f32; 3]),
}

struct Texture {
    id: GLuint,
    width: u32,
    height: u32,
    frame: u64,
    /// Every texel has alpha 255: an untinted, unfaded draw of it hides what lies beneath.
    opaque: bool,
}
impl Texture {
    fn bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}
struct Icon {
    texture: Texture,
    owner: std::sync::Weak<crate::app_artwork::Artwork>,
}
impl Drop for Texture {
    fn drop(&mut self) {
        unsafe {
            gl::DeleteTextures(1, &self.id);
        }
    }
}

#[derive(Clone, Serialize)]
pub struct GraphicsInfo {
    pub vendor: String,
    pub renderer: String,
    pub version: String,
    pub max_texture_size: u32,
    pub max_viewport: [i32; 2],
    pub fragment_highp: bool,
}

#[derive(Clone, Serialize)]
pub struct RenderStats {
    pub glass_surfaces: usize,
    pub glass_backdrop_sampling: bool,
    pub target: Size,
    pub viewport: Viewport,
    pub font_antialiasing: &'static str,
    pub font_size_snapping: bool,
    pub multisample_samples: u32,
    pub max_logical_font_px: f32,
    pub max_physical_font_px: f32,
    pub cached_glyphs: usize,
    pub glyph_tessellations: usize,
    /// Milliseconds this frame spent on first-use work: glyph outlines, logo meshes, images.
    pub glyph_ms: f64,
    pub vector_load_ms: f64,
    pub image_load_ms: f64,
    pub glass_prepare_ms: f64,
    pub glass_precomputed_loads: usize,
    pub glass_runtime_prepares: usize,
    pub glyph_failures: usize,
    pub missing_glyphs: usize,
    pub missing_images: usize,
    pub glyph_geometry_bytes: usize,
    pub cached_text_runs: usize,
    pub text_geometry_bytes: usize,
    pub text_triangles: usize,
    pub artwork_bytes: usize,
    pub vector_meshes: usize,
    pub vector_bytes: usize,
    pub vector_triangles: usize,
    pub draw_calls: usize,
    pub cpu_submission_ms: f64,
    /// Share of the drawable redrawn in the last frame (1 without partial redraw).
    pub redrawn_fraction: f64,
}
impl RenderStats {
    fn new(target: Size) -> Self {
        Self {
            glass_surfaces: 0,
            glass_backdrop_sampling: false,
            target,
            viewport: Viewport::new(target),
            font_antialiasing: "vector grayscale coverage",
            font_size_snapping: std::env::var("LUMA_FONT_SIZE_SNAP").as_deref() != Ok("0"),
            multisample_samples: 0,
            max_logical_font_px: 0.,
            max_physical_font_px: 0.,
            cached_glyphs: 0,
            glyph_tessellations: 0,
            glyph_ms: 0.,
            vector_load_ms: 0.,
            image_load_ms: 0.,
            glass_prepare_ms: 0.,
            glass_precomputed_loads: 0,
            glass_runtime_prepares: 0,
            glyph_failures: 0,
            missing_glyphs: 0,
            missing_images: 0,
            glyph_geometry_bytes: 0,
            cached_text_runs: 0,
            text_geometry_bytes: 0,
            text_triangles: 0,
            artwork_bytes: 0,
            vector_meshes: 0,
            vector_bytes: 0,
            vector_triangles: 0,
            draw_calls: 0,
            cpu_submission_ms: 0.,
            redrawn_fraction: 1.,
        }
    }
}

enum BatchKind {
    Paint {
        texture: GLuint,
        /// First quad and number of quads.
        start: usize,
        count: usize,
        traits: Traits,
        backdrop: Option<[[u8; 3]; 2]>,
        /// Drawn without blending: lets the GPU discard hidden fragments beneath.
        opaque: bool,
        /// Every fragment lies inside its shape (coverage 1): no edge distance needed.
        interior: bool,
    },
    Vector {
        path: SmallStr,
        rect: Rect,
        tint: Color,
    },
    Text {
        run: u64,
        size: f32,
        origin: [f32; 2],
        tint: Color,
        program: GLuint,
    },
}

struct Batch {
    perspective: [f32; 3],
    kind: BatchKind,
    clip: Option<Rect>,
    fade: Option<[f32; 4]>,
}

/// Mesh-program state already set within this frame, so unchanged values are not resent.
#[derive(Default)]
struct MeshState {
    /// The mesh program in use (0 after another program was bound).
    program: GLuint,
    /// The vertex array object bound for meshes (None after the paint path bound its own).
    vertex_array: Option<GLuint>,
    vector: MeshUniforms,
    /// A frame draws all its text with one of the text programs.
    text: MeshUniforms,
}

#[derive(Default)]
struct MeshUniforms {
    tint: Option<Color>,
    scale: Option<[f32; 2]>,
    embolden: Option<f32>,
}

/// A quad's attributes, to interpolate over parts of it.
struct Face {
    rect: Rect,
    uv: [f32; 4],
    radius: f32,
    border: f32,
    colors: [Color; 2],
}

impl Face {
    fn traits(&self) -> Traits {
        Traits::of(self.radius, self.border, &self.colors)
    }

    /// Adds the part [x0, y0, x1, y1] with the attributes the whole quad interpolates there.
    fn part(&self, vertices: &mut Vec<PaintVertex>, part: [f32; 4]) {
        let Self {
            rect, uv, colors, ..
        } = self;
        vertices.extend([(0, 1), (2, 1), (0, 3), (2, 3)].map(|(x, y)| {
            let (px, py) = (part[x], part[y]);
            let fx = (px - rect.x) / rect.w;
            let fy = (py - rect.y) / rect.h;
            PaintVertex {
                position: [px, py],
                uv: [uv[0] + fx * (uv[2] - uv[0]), uv[1] + fy * (uv[3] - uv[1])],
                color: std::array::from_fn(|i| colors[0][i] + (colors[1][i] - colors[0][i]) * fy),
                shape: [
                    (fx - 0.5) * rect.w,
                    (fy - 0.5) * rect.h,
                    rect.w / 2.,
                    rect.h / 2.,
                ],
                params: [self.radius, self.border],
            }
        }));
    }
}

/// A region of a quad drawn differently from the rest of it.
#[derive(Clone, Copy)]
enum Hole {
    /// Not drawn: its pixels would not change the target.
    Skip(Rect),
    /// Fully opaque: drawn without blending.
    Opaque(Rect),
    /// Fully covered but translucent: blended, without the per-fragment edge distance.
    Interior(Rect),
    /// A baked glass core partly covered by the very next opaque card face.
    CoveredGlass(Rect, Rect),
}

fn strips([l, t, r, b]: [f32; 4], [x0, y0, x1, y1]: [f32; 4]) -> impl Iterator<Item = [f32; 4]> {
    [
        [l, t, r, y0],
        [l, y1, r, b],
        [l, y0, x0, y1],
        [x1, y0, r, y1],
    ]
    .into_iter()
    .filter(|[x, y, r, b]| r > x && b > y)
}

thread_local! {
    /// Uniform locations by program and name: the driver's lookup is a string search,
    /// and every batch sets a few uniforms. Cleared whenever programs are (re)created.
    static UNIFORMS: std::cell::RefCell<HashMap<(GLuint, usize), GLint>> =
        std::cell::RefCell::new(HashMap::default());
}

/// `name` must be a static C string literal (its address is the cache key).
unsafe fn uniform_location(program: GLuint, name: *const std::ffi::c_char) -> GLint {
    UNIFORMS.with(|cache| {
        *cache
            .borrow_mut()
            .entry((program, name as usize))
            .or_insert_with(|| unsafe { gl::GetUniformLocation(program, name) })
    })
}

/// One corner of a painted quad, as paint.vert reads it.
#[repr(C)]
#[derive(Clone, Copy)]
struct PaintVertex {
    position: [f32; 2],
    uv: [f32; 2],
    color: Color,
    /// Position relative to the shape's centre, and the shape's half size.
    shape: [f32; 4],
    /// Corner radius and border width, or a negative selector (see paint.frag).
    params: [f32; 2],
}

/// The most quads 16-bit indices reach.
const MAX_QUADS: usize = u16::MAX as usize / 4;

// The paint vertex layout is shared by the VAO, startup pass and GLES fallback.
unsafe fn bind_paint(buffer: GLuint, indices: GLuint) {
    unsafe {
        gl::BindBuffer(gl::ARRAY_BUFFER, buffer);
        gl::BindBuffer(gl::ELEMENT_ARRAY_BUFFER, indices);
        let mut offset = 0;
        for (index, size) in [2, 2, 4, 4, 2].into_iter().enumerate() {
            gl::EnableVertexAttribArray(index as u32);
            gl::VertexAttribPointer(
                index as u32,
                size,
                gl::FLOAT,
                gl::FALSE,
                size_of::<PaintVertex>() as GLint,
                (offset * size_of::<f32>()) as *const _,
            );
            offset += size as usize;
        }
    }
}

/// What every quad of a batch has in common, for choosing a short shader without reading
/// the vertices again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Traits(u8);

impl Traits {
    /// Wallpaper with folded full-screen fills.
    const FOLDED: u8 = 1;
    const SHADOW: u8 = 1 << 1;
    /// Glass, or the baked core of it.
    const GLASS: u8 = 1 << 2;
    /// A filled rounded rect without a border.
    const FILL: u8 = 1 << 3;
    /// A plain image without corners.
    const SQUARE: u8 = 1 << 4;
    /// Untinted.
    const WHITE: u8 = 1 << 5;
    /// Filled or bordered, with a crisp edge.
    const EDGED: u8 = 1 << 6;

    fn of(radius: f32, border: f32, colors: &[Color]) -> Self {
        let bit = |condition: bool, bit: u8| if condition { bit } else { 0 };
        Self(
            bit(radius == -2., Self::FOLDED)
                | bit(radius >= 0. && border < 0. && border > -999., Self::SHADOW)
                | bit(border == -1000. || border == -2000., Self::GLASS)
                | bit(radius >= 0. && border == 0., Self::FILL)
                | bit(radius == -1., Self::SQUARE)
                | bit(colors.iter().all(|color| *color == [1.; 4]), Self::WHITE)
                | bit(radius >= 0. && border >= 0., Self::EDGED),
        )
    }

    fn all(self, bits: u8) -> bool {
        self.0 & bits == bits
    }
}

fn full_screen(rect: &Rect) -> bool {
    rect.x <= 0. && rect.y <= 0. && rect.x + rect.w >= 1920. && rect.y + rect.h >= 1080.
}

/// An opaque, untinted, square full-screen image: the wallpaper that scrims can fold into.
fn plain_wallpaper(command: &Draw) -> Option<&SmallStr> {
    match command {
        Draw::Image(path, rect, radius, false) if full_screen(rect) && *radius <= 0. => Some(path),
        Draw::TintedImage(path, rect, radius, false, tint)
            if full_screen(rect) && *radius <= 0. && *tint == [1.; 4] =>
        {
            Some(path)
        }
        _ => None,
    }
}

/// A full-screen translucent fill without corners or border: a flat colour or a vertical
/// gradient (straight alpha, interpolated like the paint shader's vertex colours).
enum Scrim {
    Flat(Color),
    Gradient(Color, Color),
}
impl Scrim {
    fn of(command: &Draw) -> Option<Self> {
        match command {
            Draw::Shape(rect, radius, border, color)
                if full_screen(rect) && *radius <= 0. && *border <= 0. =>
            {
                Some(Self::Flat(*color))
            }
            Draw::RoundedGradient(rect, radius, top, bottom)
                if full_screen(rect) && *radius <= 0. =>
            {
                Some(Self::Gradient(*top, *bottom))
            }
            _ => None,
        }
    }
    fn at(&self, t: f32) -> Color {
        match self {
            Self::Flat(color) => *color,
            Self::Gradient(top, bottom) => {
                std::array::from_fn(|i| top[i] + (bottom[i] - top[i]) * t)
            }
        }
    }
}

fn intersect(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    let x = a[0].max(b[0]);
    let y = a[1].max(b[1]);
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let top = (a[1] + a[3]).min(b[1] + b[3]);
    [x, y, (right - x).max(0), (top - y).max(0)]
}

/// TV drivers on which the split paint programs were measured faster and compared pixel by pixel
/// with the general program: webOS 5 (LG UN71) and webOS 6 (LG B1).
fn verified_mali(renderer: &str, version: &str) -> bool {
    [
        ("Mali-TDVX", "OpenGL ES 3.2 v1.r11p0"),
        ("Mali-G52", "OpenGL ES 3.2 v1.r23p0"),
    ]
    .iter()
    .any(|(name, driver)| renderer == *name && version.starts_with(driver))
}

/// Square images skip the rounded-rectangle distance field: a negative radius selects the
/// shader's plain texture path. Per pixel that field cost as much as the rest of the Home scene
/// on a webOS 5 Mali for the full-screen wallpaper.
fn plain_radius(radius: f32) -> f32 {
    if radius > 0. { radius } else { -1. }
}

/// Measurement aid: LUMA_PROFILE_SKIP=wallpaper,image,app,shape,gradient,shadow,text or all
/// leaves those draws out, to find which part of the scene costs the GPU time.
fn profile_skip(command: &Draw) -> bool {
    static SKIP: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    let skip = SKIP.get_or_init(|| {
        std::env::var("LUMA_PROFILE_SKIP")
            .map(|value| value.split(',').map(str::to_owned).collect())
            .unwrap_or_default()
    });
    if skip.is_empty() {
        return false;
    }
    let kind = match command {
        Draw::Image(_, rect, ..) | Draw::TintedImage(_, rect, ..)
            if rect.w >= 1920. && rect.h >= 1080. =>
        {
            "wallpaper"
        }
        Draw::Image(..) | Draw::TintedImage(..) => "image",
        Draw::AppImage(..) => "app",
        Draw::Shape(..) => "shape",
        Draw::Glass(..) => "glass",
        Draw::RoundedGradient(..) => "gradient",
        Draw::Shadow(..) => "shadow",
        Draw::Text(..) => "text",
        Draw::Clip(_) | Draw::EdgeFade(_) => return false,
        Draw::Perspective(_) => return false,
    };
    skip.iter().any(|entry| entry == kind || entry == "all")
}

/// Stem emboldening for small text, in physical pixels per edge: thin stems get an opaque
/// core instead of only grey edge pixels, which a TV's 2x scale-up would soften further.
/// Full strength up to 16 physical pixels, none from 28. Zero in the default MSAA mode.
fn embolden(physical_size: f32, strength: f32) -> f32 {
    strength * ((28. - physical_size) / 12.).clamp(0., 1.)
}

/// Quantize the em size before layout, not individual outline vertices. Round
/// down so text fitted by the view's unsnapped metrics cannot grow and wrap.
/// Rounding in logical pixels would miss fractional drawable densities; rounding
/// only in the shader would leave advances out of step with the visible glyphs.
fn physical_font_size(size: f32, scale: f32, snap: bool) -> f32 {
    if snap {
        (size * scale).floor().max(1.) / scale
    } else {
        size
    }
}

/// Pixel size, corner radius and blur of a cached shadow coverage texture.
pub type ShadowKey = (u32, u32, u32, u32);

fn snap_rect(rect: Rect, scale: f32) -> Rect {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*ENABLED.get_or_init(|| std::env::var("LUMA_SNAP").as_deref() != Ok("0")) {
        return rect;
    }
    let scale = scale.max(0.01);
    let snap = |value: f32| (value * scale).round() / scale;
    let (x0, y0) = (snap(rect.x), snap(rect.y));
    // Never collapse a visible hairline.
    let x1 = snap(rect.x + rect.w).max(x0 + 1. / scale);
    let y1 = snap(rect.y + rect.h).max(y0 + 1. / scale);
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

struct GlassInterior {
    key: (GLuint, u32, u32, [i32; 4]),
    texture: GLuint,
    framebuffer: GLuint,
}

struct PaintPrograms {
    flat: GLuint,
    folded: GLuint,
    shadow: GLuint,
    texture: GLuint,
    tinted: GLuint,
    shape: GLuint,
    app: GLuint,
    /// App artwork that is translucent or on its rounded edge (see app-shape.frag).
    app_shape: GLuint,
    /// Resting glass interiors read from the baked texture (see glass-interior.frag).
    glass: GLuint,
    /// Resting glass in one draw: rims shaded as paint.frag, the -2000 core from the bake.
    glass_rim: GLuint,
}

impl Drop for PaintPrograms {
    fn drop(&mut self) {
        for id in [
            self.flat,
            self.folded,
            self.shadow,
            self.texture,
            self.tinted,
            self.shape,
            self.app,
            self.app_shape,
            self.glass,
            self.glass_rim,
        ] {
            if id != 0 {
                unsafe { gl::DeleteProgram(id) };
            }
        }
    }
}

impl PaintPrograms {
    /// Use a short shader only if every quad in this batch takes the same paint path.
    fn select(&self, traits: Traits, interior: bool, app: bool, fallback: GLuint) -> GLuint {
        if traits.all(Traits::FOLDED) {
            return self.folded;
        }
        if traits.all(Traits::SHADOW) {
            return self.shadow;
        }
        // Glass (border -1000) only takes an interior batch from a baked split (see build).
        if traits.all(Traits::GLASS) {
            return if interior { self.glass } else { self.glass_rim };
        }
        let inside = interior && traits.all(Traits::FILL);
        if inside && app {
            return self.app;
        }
        if inside || traits.all(Traits::SQUARE) {
            return if traits.all(Traits::WHITE) {
                self.texture
            } else {
                self.tinted
            };
        }
        match (app, traits.all(Traits::EDGED)) {
            (false, true) => self.shape,
            (true, true) => self.app_shape,
            _ => fallback,
        }
    }
}

pub struct Renderer {
    pub transparent: bool,
    /// Bakes resting glass interiors for the current backdrop (glass-bake.frag), or 0.
    glass_bake_program: GLuint,
    /// The baked interior and the (backdrop texture, drawable size, viewport) it was made for.
    glass_interior: Option<GlassInterior>,
    /// This frame's baked interior texture, when glass may be split (set before build).
    glass_split: Option<GLuint>,
    /// What every program's edge fade and perspective are set to; None when unknown.
    applied_fade: Option<Option<[f32; 4]>>,
    applied_perspective: Option<[f32; 3]>,
    paint_size: Option<Size>,
    glass_uniforms: Option<(bool, f32)>,
    paint_programs: Option<PaintPrograms>,
    program: GLuint,
    vector_program: GLuint,
    /// For multisampled targets and with an antialiasing fringe (see text_program).
    text_programs: [Option<GLuint>; 2],
    shader_prefixes: [String; 2],
    text_embolden: f32,
    buffer: GLuint,
    vao: GLuint,
    /// Whether meshes have their own vertex array objects (see vector::use_vertex_arrays).
    vertex_arrays: bool,
    /// With vertex arrays: the paint attributes over `buffer`, set up once (else 0).
    paint_array: GLuint,
    white: Texture,
    text: TextCache,
    textures: HashMap<SmallStr, Option<Texture>>,
    texture_bytes: usize,
    /// Installed-app and widget images. Only the GPU holds their pixels, so they stay for as
    /// long as their artwork does; the artwork cache bounds them.
    icons: HashMap<SmallStr, Icon>,
    /// Shadow coverage by drawable size, radius and blur (bits), computed once on the CPU.
    shadows: HashMap<(u32, u32, u32, u32), Texture>,
    /// Shadows seen without a texture yet: (quad, radius, blur), prepared while idle.
    pending_shadows: Vec<(Rect, f32, f32)>,
    preparing_shadow: bool,
    vectors: HashMap<SmallStr, Option<vector::Mesh>>,
    vector_bytes: usize,
    /// Four per quad, drawn through `quad_indices`.
    vertices: Vec<PaintVertex>,
    quad_indices: GLuint,
    /// Quads `quad_indices` covers so far.
    indexed_quads: usize,
    batches: Vec<Batch>,
    perspective: [f32; 3],
    clip: Option<Rect>,
    fade: Option<[f32; 4]>,
    frame: u64,
    stats: RenderStats,
    pub info: GraphicsInfo,
}

impl Renderer {
    pub fn new(faces: Faces, gles: bool, text_embolden: f32) -> Result<Self, String> {
        let mut max_texture_size = 0;
        let mut max_viewport = [0; 2];
        let mut precision = 0;
        unsafe {
            gl::GetIntegerv(gl::MAX_TEXTURE_SIZE, &mut max_texture_size);
            gl::GetIntegerv(gl::MAX_VIEWPORT_DIMS, max_viewport.as_mut_ptr());
            if gles && gl::GetShaderPrecisionFormat::is_loaded() {
                let mut range = [0; 2];
                gl::GetShaderPrecisionFormat(
                    gl::FRAGMENT_SHADER,
                    gl::HIGH_FLOAT,
                    range.as_mut_ptr(),
                    &mut precision,
                );
            }
        }
        let fragment_highp = !gles || precision > 0;
        let renderer_name = gl_string(gl::RENDERER);
        let version_name = gl_string(gl::VERSION);
        let verified_mali = gles && verified_mali(&renderer_name, &version_name);
        let use_paint_programs = match std::env::var("LUMA_PAINT_SHADERS").as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => verified_mali,
        };
        let qualifier = if fragment_highp { "highp" } else { "mediump" };
        let vertex_prefix = if gles {
            format!("#version 100\nprecision highp float;\n#define PAINT_PRECISION {qualifier}\n")
        } else {
            "#version 150\n#define attribute in\n#define varying out\n#define PAINT_PRECISION\n"
                .into()
        };
        let vertex_prefix = vertex_prefix + include_str!("shaders/perspective.glsl");
        let fragment_prefix = if gles {
            format!(
                "#version 100\nprecision {qualifier} float;\n#define PAINT_PRECISION {qualifier}\n"
            )
        } else {
            "#version 150\n#define varying in\n#define texture2D texture\nout vec4 out_color;\n#define gl_FragColor out_color\n#define PAINT_PRECISION\n".into()
        };
        UNIFORMS.with(|cache| cache.borrow_mut().clear());
        let program = link(
            &(vertex_prefix.clone() + include_str!("shaders/paint.vert")),
            &(fragment_prefix.clone() + include_str!("shaders/paint.frag")),
            &[c"a_position", c"a_uv", c"a_color", c"a_shape", c"a_params"],
        )?;
        let paint_programs = if use_paint_programs {
            let build = |source: &str| {
                link(
                    &(vertex_prefix.clone() + include_str!("shaders/paint.vert")),
                    &(fragment_prefix.clone() + source),
                    &[c"a_position", c"a_uv", c"a_color", c"a_shape", c"a_params"],
                )
            };
            let load = || -> Result<PaintPrograms, String> {
                let mut programs = PaintPrograms {
                    flat: 0,
                    folded: 0,
                    shadow: 0,
                    texture: 0,
                    tinted: 0,
                    shape: 0,
                    app: 0,
                    app_shape: 0,
                    glass: 0,
                    glass_rim: 0,
                };
                programs.flat = build(include_str!("shaders/flat.frag"))?;
                // The folded shader preserves the conditional add and rounding of paint.frag.
                programs.folded = build(include_str!("shaders/folded.frag"))?;
                programs.shadow = build(include_str!("shaders/shadow.frag"))?;
                programs.texture = build(include_str!("shaders/texture.frag"))?;
                programs.tinted = build(include_str!("shaders/tinted.frag"))?;
                programs.shape = build(include_str!("shaders/shape.frag"))?;
                programs.app = build(include_str!("shaders/app-interior.frag"))?;
                programs.app_shape = build(include_str!("shaders/app-shape.frag"))?;
                programs.glass = build(include_str!("shaders/glass-interior.frag"))?;
                programs.glass_rim = build(
                    &("#define GLASS_ONLY 1\n".to_owned() + include_str!("shaders/paint.frag")),
                )?;
                Ok(programs)
            };
            load()
                .inspect_err(|error| eprintln!("Specialized paint shaders unavailable: {error}"))
                .ok()
        } else {
            None
        };
        let glass_bake_program = if paint_programs.is_some() {
            link(
                &(vertex_prefix.clone() + include_str!("shaders/paint.vert")),
                &(fragment_prefix.clone() + include_str!("shaders/glass-bake.frag")),
                &[c"a_position", c"a_uv", c"a_color", c"a_shape", c"a_params"],
            )
            .inspect_err(|error| eprintln!("Glass interior bake unavailable: {error}"))
            .unwrap_or(0)
        } else {
            0
        };
        let vector_program = match link(
            &(vertex_prefix.clone() + include_str!("shaders/vector.vert")),
            &(fragment_prefix.clone() + include_str!("shaders/vector.frag")),
            &[c"a_position", c"a_edge", c"a_color"],
        ) {
            Ok(program) => program,
            Err(error) => {
                unsafe { gl::DeleteProgram(program) };
                return Err(error);
            }
        };
        // The window's sample count decides which text program every frame uses.
        let mut samples = 0;
        unsafe { gl::GetIntegerv(gl::SAMPLES, &mut samples) };
        let soft = samples <= 1;
        let shader_prefixes = [vertex_prefix, fragment_prefix];
        let mut text_programs = [None; 2];
        match link_text(&shader_prefixes, soft) {
            Ok(program) => text_programs[usize::from(soft)] = Some(program),
            Err(error) => {
                unsafe {
                    gl::DeleteProgram(program);
                    gl::DeleteProgram(vector_program);
                }
                return Err(error);
            }
        }
        let mut buffer = 0;
        let mut quad_indices = 0;
        let mut vao = 0;
        let vertex_arrays;
        let mut paint_array = 0;
        unsafe {
            if !gles {
                gl::GenVertexArrays(1, &mut vao);
                gl::BindVertexArray(vao);
            }
            gl::GenBuffers(1, &mut buffer);
            gl::GenBuffers(1, &mut quad_indices);
            // Meshes record their attribute setup in vertex array objects where the context
            // has them (desktop core, GLES 3): TV drivers charge for every state call.
            vertex_arrays = gl::GenVertexArrays::is_loaded()
                && gl::BindVertexArray::is_loaded()
                && gl::DeleteVertexArrays::is_loaded()
                && (!gles || gl_string(gl::VERSION).starts_with("OpenGL ES 3"))
                && std::env::var("LUMA_VAO").as_deref() != Ok("0");
            vector::use_vertex_arrays(vertex_arrays);
            if vertex_arrays {
                gl::GenVertexArrays(1, &mut paint_array);
                gl::BindVertexArray(paint_array);
                bind_paint(buffer, quad_indices);
                gl::BindVertexArray(vao);
            }
            gl::Enable(gl::BLEND);
            // Preserve an opaque destination alpha. Using BlendFunc for both
            // channels makes translucent UI darken again in PNG/window compositing.
            gl::BlendFuncSeparate(
                gl::SRC_ALPHA,
                gl::ONE_MINUS_SRC_ALPHA,
                gl::ONE,
                gl::ONE_MINUS_SRC_ALPHA,
            );
            gl::Disable(gl::DEPTH_TEST);
            gl::PixelStorei(gl::UNPACK_ALIGNMENT, 1);
        }
        let white = texture(1, 1, &[255; 4], true);
        Ok(Self {
            transparent: false,
            program,
            glass_bake_program,
            glass_interior: None,
            glass_split: None,
            applied_fade: None,
            applied_perspective: None,
            paint_size: None,
            glass_uniforms: None,
            paint_programs,
            vector_program,
            text_programs,
            shader_prefixes,
            text_embolden,
            buffer,
            vao,
            vertex_arrays,
            paint_array,
            white,
            text: TextCache::new(faces),
            textures: HashMap::default(),
            texture_bytes: 0,
            icons: HashMap::default(),
            shadows: HashMap::default(),
            pending_shadows: Vec::new(),
            preparing_shadow: false,
            vectors: HashMap::default(),
            vector_bytes: 0,
            vertices: Vec::with_capacity(1024),
            quad_indices,
            indexed_quads: 0,
            batches: Vec::new(),
            perspective: [0.; 3],
            clip: None,
            fade: None,
            frame: 0,
            stats: RenderStats::new(Size::HD),
            info: GraphicsInfo {
                vendor: gl_string(gl::VENDOR),
                renderer: renderer_name,
                version: version_name,
                max_texture_size: max_texture_size.max(0) as u32,
                max_viewport,
                fragment_highp,
            },
        })
    }

    /// Whether idle preparation may add text runs without evicting ones it prepared earlier.
    pub fn text_cache_has_room(&self) -> bool {
        self.text.has_room()
    }

    /// The text program for multisampled targets, or the one drawing its own antialiasing
    /// fringe (`soft`). The second one is linked when first needed: a TV window uses one kind,
    /// and only pictures for the companion page use the other.
    fn text_program(&mut self, soft: bool) -> GLuint {
        let index = usize::from(soft);
        *self.text_programs[index].get_or_insert_with(|| {
            // Uniforms of a new program start out unset.
            self.applied_fade = None;
            self.applied_perspective = None;
            link_text(&self.shader_prefixes, soft)
                .inspect_err(|error| eprintln!("Luma text shader: {error}"))
                .unwrap_or(0)
        })
    }

    fn quad(
        &mut self,
        rect: Rect,
        uv: [f32; 4],
        radius: f32,
        border: f32,
        color: Color,
        texture: GLuint,
    ) {
        self.gradient_quad(
            rect,
            uv,
            radius,
            border,
            [color, color],
            texture,
            None,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn gradient_quad(
        &mut self,
        rect: Rect,
        uv: [f32; 4],
        radius: f32,
        border: f32,
        colors: [Color; 2],
        texture: GLuint,
        backdrop: Option<[[u8; 3]; 2]>,
        hole: Option<Hole>,
    ) {
        if rect.w <= 0. || rect.h <= 0. {
            return;
        }
        let rect = self.snap(rect);
        // Pixels inside `hole` would leave the target unchanged (zero coverage) or are
        // overdrawn by an opaque draw: rasterize only the four strips around it.
        if let Some(region) = hole {
            let (Hole::Skip(hole)
            | Hole::Opaque(hole)
            | Hole::Interior(hole)
            | Hole::CoveredGlass(hole, _)) = region;
            // Whole physical pixels, rounded inward: the strips meet on pixel boundaries.
            let scale = self.stats.viewport.scale.max(0.01);
            let (left, top) = (
                (hole.x * scale).ceil() / scale,
                (hole.y * scale).ceil() / scale,
            );
            let right = ((hole.x + hole.w) * scale).floor() / scale;
            let bottom = ((hole.y + hole.h) * scale).floor() / scale;
            let hole = Rect::new(left, top, right - left, bottom - top);
            let x0 = hole.x.max(rect.x);
            let y0 = hole.y.max(rect.y);
            let x1 = (hole.x + hole.w).min(rect.x + rect.w);
            let y1 = (hole.y + hole.h).min(rect.y + rect.h);
            if x1 - x0 >= 8. && y1 - y0 >= 8. {
                let face = Face {
                    rect,
                    uv,
                    radius,
                    border,
                    colors,
                };
                let traits = face.traits();
                let start = self.quads();
                let (left, top) = (rect.x, rect.y);
                let (right, bottom) = (rect.x + rect.w, rect.y + rect.h);
                for strip in strips([left, top, right, bottom], [x0, y0, x1, y1]) {
                    face.part(&mut self.vertices, strip);
                }
                self.paint_batch(start, traits, texture, backdrop, false, false);
                if !matches!(region, Hole::Skip(_)) {
                    let start = self.quads();
                    let core = [x0, y0, x1, y1];
                    let hidden = if let Hole::CoveredGlass(_, cover) = region {
                        let a = x0.max((cover.x * scale).ceil() / scale);
                        let b = y0.max((cover.y * scale).ceil() / scale);
                        let c = x1.min(((cover.x + cover.w) * scale).floor() / scale);
                        let d = y1.min(((cover.y + cover.h) * scale).floor() / scale);
                        (c > a && d > b).then_some([a, b, c, d])
                    } else {
                        None
                    };
                    if let Some(hidden) = hidden {
                        for strip in strips(core, hidden) {
                            face.part(&mut self.vertices, strip);
                        }
                    } else {
                        face.part(&mut self.vertices, core);
                    }
                    let opaque = matches!(region, Hole::Opaque(_));
                    self.paint_batch(start, traits, texture, backdrop, opaque, true);
                }
                return;
            }
        }
        let start = self.quads();
        let half = [rect.w / 2., rect.h / 2.];
        for (x, y) in [(0., 0.), (1., 0.), (0., 1.), (1., 1.)] {
            self.vertices.push(PaintVertex {
                position: [rect.x + x * rect.w, rect.y + y * rect.h],
                uv: [uv[0] + x * (uv[2] - uv[0]), uv[1] + y * (uv[3] - uv[1])],
                color: colors[y as usize],
                shape: [(x - 0.5) * rect.w, (y - 0.5) * rect.h, half[0], half[1]],
                params: [radius, border],
            });
        }
        let traits = Traits::of(radius, border, &colors);
        self.paint_batch(start, traits, texture, backdrop, false, false);
    }

    /// Complete quads so far.
    fn quads(&self) -> usize {
        self.vertices.len() / 4
    }

    /// The interior of an app face or image that completely covers earlier draws.
    fn opaque_cover(&self, next: Option<&Draw>) -> Option<Rect> {
        let (rect, radius) = match next? {
            Draw::AppImage(image, rect, radius, tint)
                if tint[3] >= 1. && !image.key.starts_with("widget-image:") =>
            {
                (*rect, *radius)
            }
            Draw::Image(path, rect, radius, false)
            | Draw::TintedImage(path, rect, radius, false, [_, _, _, 1.])
                if !path.ends_with(".lvec")
                    && self
                        .textures
                        .get(path.as_str())
                        .is_some_and(|t| t.as_ref().is_some_and(|t| t.opaque)) =>
            {
                (*rect, *radius)
            }
            _ => return None,
        };
        self.fill_interior(rect, radius)
    }

    /// The opaque region of the later draw that covers `rect`'s centre, before the clip or
    /// edge fade changes: whatever is drawn in between there is overdrawn by it too.
    fn cover_after(&self, later: &[Draw], rect: Rect) -> Option<Rect> {
        let (cx, cy) = (rect.x + rect.w / 2., rect.y + rect.h / 2.);
        for command in later.iter().take(512) {
            if matches!(command, Draw::Clip(_) | Draw::EdgeFade(_)) {
                return None;
            }
            // Keep the shadow mask's sampling grid when a face is being tinted.
            if matches!(command, Draw::AppImage(..) | Draw::Image(..))
                && let Some(hole) = self.opaque_cover(Some(command))
                && hole.x <= cx
                && cx <= hole.x + hole.w
                && hole.y <= cy
                && cy <= hole.y + hole.h
            {
                return Some(hole);
            }
        }
        None
    }

    /// The part of a glass rect where paint.frag takes its interior path (depth at least two
    /// bevels): along the straight edges, a pixel clear of that depth. None if too small.
    fn glass_core(&self, rect: Rect, radius: f32) -> Option<Rect> {
        let rect = self.snap(rect);
        let radius = radius.min(rect.w / 2.).min(rect.h / 2.).max(0.);
        let depth = 2. * (radius * 0.22).clamp(4., 10.) + 1.;
        let (x, y) = (radius.max(depth), depth);
        let core = Rect::new(rect.x + x, rect.y + y, rect.w - 2. * x, rect.h - 2. * y);
        (core.w >= 8. && core.h >= 8.).then_some(core)
    }

    /// One draw per glass: the core (last batch) joins its rim strips with border -2000, which
    /// the glass program reads from the baked texture.
    fn merge_glass_core(&mut self) {
        if self.batches.len() < 2 {
            return;
        }
        let Some(Batch {
            kind:
                BatchKind::Paint {
                    start,
                    count,
                    interior: true,
                    ..
                },
            ..
        }) = self.batches.last()
        else {
            return;
        };
        let (start, count) = (*start, *count);
        let previous = self.batches.len() - 2;
        let BatchKind::Paint {
            start: strip_start,
            count: strip_count,
            interior: false,
            ..
        } = &mut self.batches[previous].kind
        else {
            return;
        };
        if *strip_start + *strip_count != start {
            return;
        }
        *strip_count += count;
        for vertex in &mut self.vertices[start * 4..(start + count) * 4] {
            vertex.params[1] = -2000.;
        }
        self.batches.pop();
    }

    /// Renders resting glass interiors for `backdrop` into a drawable-sized texture, once per
    /// backdrop, drawable and viewport, with the same vertex path as normal drawing.
    fn bake_glass_interior(&mut self, backdrop: GLuint, width: u32, height: u32) -> Option<GLuint> {
        // The same viewport build() derives for this frame (stats still hold the last one).
        let viewport = Viewport::new(Size::new(width, height));
        let view = [viewport.x, viewport.y, viewport.width, viewport.height];
        let key = (backdrop, width, height, view);
        if let Some(baked) = &self.glass_interior
            && baked.key == key
        {
            return Some(baked.texture);
        }
        if let Some(old) = self.glass_interior.take() {
            unsafe {
                gl::DeleteFramebuffers(1, &old.framebuffer);
                gl::DeleteTextures(1, &old.texture);
            }
        }
        let started = Instant::now();
        let (mut texture, mut framebuffer, mut buffer, mut previous) = (0, 0, 0, 0);
        let quad = [(0., 0.), (1., 0.), (0., 1.), (1., 1.)].map(|(x, y)| PaintVertex {
            position: [x * 1920., y * 1080.],
            uv: [0.; 2],
            color: [1.; 4],
            shape: [0.; 4],
            params: [0.; 2],
        });
        let complete = unsafe {
            gl::GetIntegerv(gl::FRAMEBUFFER_BINDING, &mut previous);
            gl::GenTextures(1, &mut texture);
            gl::BindTexture(gl::TEXTURE_2D, texture);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);
            gl::TexImage2D(
                gl::TEXTURE_2D,
                0,
                gl::RGBA as i32,
                width as i32,
                height as i32,
                0,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                std::ptr::null(),
            );
            gl::GenFramebuffers(1, &mut framebuffer);
            gl::BindFramebuffer(gl::FRAMEBUFFER, framebuffer);
            gl::FramebufferTexture2D(
                gl::FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_2D,
                texture,
                0,
            );
            let complete = gl::CheckFramebufferStatus(gl::FRAMEBUFFER) == gl::FRAMEBUFFER_COMPLETE;
            if complete {
                gl::Disable(gl::SCISSOR_TEST);
                gl::Disable(gl::BLEND);
                gl::Viewport(viewport.x, viewport.y, viewport.width, viewport.height);
                gl::UseProgram(self.glass_bake_program);
                gl::Uniform1i(
                    uniform_location(self.glass_bake_program, c"u_glass_a".as_ptr()),
                    1,
                );
                gl::ActiveTexture(gl::TEXTURE1);
                gl::BindTexture(gl::TEXTURE_2D, backdrop);
                gl::ActiveTexture(gl::TEXTURE0);
                if self.vao != 0 {
                    gl::BindVertexArray(self.vao);
                }
                gl::GenBuffers(1, &mut buffer);
                bind_paint(buffer, self.quad_indices);
                gl::BufferData(
                    gl::ARRAY_BUFFER,
                    size_of_val(&quad) as isize,
                    quad.as_ptr().cast(),
                    gl::STATIC_DRAW,
                );
                gl::DrawArrays(gl::TRIANGLE_STRIP, 0, 4);
                gl::DeleteBuffers(1, &buffer);
                gl::Enable(gl::BLEND);
            }
            gl::BindFramebuffer(gl::FRAMEBUFFER, previous as GLuint);
            complete
        };
        if !complete {
            unsafe {
                gl::DeleteFramebuffers(1, &framebuffer);
                gl::DeleteTextures(1, &texture);
            }
            eprintln!("Luma glass interior: framebuffer incomplete");
            self.glass_bake_program = 0;
            return None;
        }
        self.stats.glass_prepare_ms += started.elapsed().as_secs_f64() * 1000.;
        self.glass_interior = Some(GlassInterior {
            key,
            texture,
            framebuffer,
        });
        Some(texture)
    }

    /// A translucent fill's fully covered part, split off only where a short shader then
    /// draws it: the general paint shader would compute the same edge distance anyway.
    fn translucent_interior(&self, rect: Rect, radius: f32) -> Option<Hole> {
        self.paint_programs.as_ref()?;
        self.fill_interior(rect, radius).map(Hole::Interior)
    }

    /// The part of a rounded rect drawn with full coverage: inside the rounded corners, two
    /// pixels clear of the antialiased edge and within an edge fade's plateau. Opaque fills
    /// draw it without blending; translucent ones still skip the edge distance there.
    fn fill_interior(&self, rect: Rect, radius: f32) -> Option<Rect> {
        let mut hole = self.snap(rect).inset(radius.max(0.) * 0.3 + 2.);
        if let Some([_, top, bottom, _]) = self.fade.filter(|fade| fade[1] > fade[0]) {
            let y0 = hole.y.max(top);
            let y1 = (hole.y + hole.h).min(bottom);
            hole = Rect::new(hole.x, y0, hole.w, y1 - y0);
        }
        (hole.w > 0. && hole.h > 0.).then_some(hole)
    }

    /// A texture holding a shadow's coverage at each drawable pixel of its snapped quad,
    /// computed with the paint shader's formula: drawn 1:1, it reproduces that shader's
    /// output up to 8-bit rounding, without its per-fragment distance and smoothstep.
    /// None for very large shadows, which keep the shader path.
    fn shadow_texture(&mut self, quad: Rect, radius: f32, blur: f32) -> Option<GLuint> {
        static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if !*ENABLED.get_or_init(|| std::env::var("LUMA_SHADOW_TEXTURES").as_deref() != Ok("0"))
            || blur <= 0.
        {
            return None;
        }
        let key = self.shadow_key_of(quad, radius, blur);
        let quad = self.snap(quad);
        let scale = self.stats.viewport.scale.max(0.01);
        let (width, height) = (key.0, key.1);
        let texels = width as usize * height as usize;
        if width == 0 || height == 0 || texels > SHADOW_TEXELS {
            return None;
        }
        let frame = self.frame;
        if let Some(texture) = self.shadows.get_mut(&key) {
            texture.frame = frame;
            return Some(texture.id);
        }
        // Computing coverage costs CPU time a frame cannot spare: draw this one with the
        // shader and prepare the texture while idle (see prepare_idle).
        if !self.preparing_shadow {
            if !self
                .pending_shadows
                .iter()
                .any(|(q, r, b)| q.w == quad.w && q.h == quad.h && *r == radius && *b == blur)
            {
                self.pending_shadows.push((quad, radius, blur));
            }
            return None;
        }
        let mut used: usize = self
            .shadows
            .values()
            .map(|t| t.width as usize * t.height as usize)
            .sum();
        if used + texels > SHADOW_BUDGET {
            let mut old: Vec<_> = self
                .shadows
                .iter()
                .filter(|(_, t)| t.frame != frame)
                .map(|(key, t)| (*key, t.frame))
                .collect();
            old.sort_by_key(|(_, frame)| *frame);
            for (key, _) in old {
                if used + texels <= SHADOW_BUDGET {
                    break;
                }
                if let Some(t) = self.shadows.remove(&key) {
                    used -= t.width as usize * t.height as usize;
                }
            }
            if used + texels > SHADOW_BUDGET {
                return None;
            }
        }
        let started = Instant::now();
        let pixels = shadow_mask(quad, radius, blur, scale, width, height);
        self.stats.image_load_ms += started.elapsed().as_secs_f64() * 1000.;
        let mut texture = if self.info.version.starts_with("OpenGL ES 3") {
            upload_texture(width, height, &pixels, true)
        } else {
            let rgba: Vec<u8> = pixels
                .iter()
                .flat_map(|&alpha| [255, 255, 255, alpha])
                .collect();
            texture(width, height, &rgba, false)
        };
        texture.frame = frame;
        let id = texture.id;
        self.shadows.insert(key, texture);
        Some(id)
    }

    /// Processes one pending shadow. Its cached coverage may now differ from the shader.
    /// Call when nothing animates: the next frame draws that shadow from the texture.
    /// Returns the texture's key: only shadows with that key look different now.
    pub fn prepare_idle(&mut self) -> Option<ShadowKey> {
        let (quad, radius, blur) = self.pending_shadows.pop()?;
        self.preparing_shadow = true;
        self.shadow_texture(quad, radius, blur);
        self.preparing_shadow = false;
        Some(self.shadow_key_of(quad, radius, blur))
    }

    /// The cached coverage texture a shadow command draws from, once prepared.
    pub fn shadow_key(&self, draw: &Draw) -> Option<ShadowKey> {
        match draw {
            Draw::Shadow(rect, radius, blur, _) if *blur > 0. => {
                Some(self.shadow_key_of(rect.inset(-*blur), *radius, *blur))
            }
            _ => None,
        }
    }

    fn shadow_key_of(&self, quad: Rect, radius: f32, blur: f32) -> ShadowKey {
        let quad = self.snap(quad);
        let scale = self.stats.viewport.scale.max(0.01);
        (
            (quad.w * scale).round() as u32,
            (quad.h * scale).round() as u32,
            radius.to_bits(),
            blur.to_bits(),
        )
    }

    /// Whether an image path already has a texture (or a cached failure).
    pub fn has_image(&self, path: &str) -> bool {
        self.textures.contains_key(path)
    }

    /// Loads a vector logo's mesh ahead of its first draw. True when it was not loaded yet.
    pub fn preload_vector(&mut self, path: &str) -> bool {
        if self.vectors.contains_key(path) {
            return false;
        }
        self.load_vector(path.into());
        true
    }

    fn load_vector(&mut self, path: SmallStr) {
        let mesh = vector::Mesh::load(path.as_ref())
            .map_err(|error| eprintln!("{error}"))
            .ok();
        self.vector_bytes += mesh.as_ref().map_or(0, |mesh| mesh.bytes);
        self.vectors.insert(path, mesh);
    }

    /// Uploads an image decoded elsewhere, so its first draw does not decode it.
    pub fn adopt_image(&mut self, path: &str, image: Option<crate::pixels::Pixels>) {
        if !self.textures.contains_key(path) {
            self.insert_texture(path.into(), image);
        }
    }

    fn insert_texture(&mut self, key: SmallStr, image: Option<crate::pixels::Pixels>) {
        let texture = image.map(|image| {
            let mut texture = texture(image.width, image.height, image.bytes(), image.opaque);
            texture.frame = self.frame;
            self.texture_bytes += texture.bytes();
            texture
        });
        self.textures.insert(key, texture);
    }

    /// Appends the quads added since `start`, merged into the previous batch when it uses the
    /// same texture, clip and fade.
    fn paint_batch(
        &mut self,
        start: usize,
        traits: Traits,
        texture: GLuint,
        backdrop: Option<[[u8; 3]; 2]>,
        opaque: bool,
        interior: bool,
    ) {
        let count = self.quads() - start;
        if count == 0 || start + count > MAX_QUADS {
            self.vertices.truncate(start * 4);
            return;
        }
        if let Some(batch) = self.batches.last_mut() {
            let same_clip = match (batch.clip, self.clip) {
                (None, None) => true,
                (Some(a), Some(b)) => a.x == b.x && a.y == b.y && a.w == b.w && a.h == b.h,
                _ => false,
            };
            let same_clip = same_clip && self.perspective == batch.perspective;
            if same_clip
                && batch.fade == self.fade
                && let BatchKind::Paint {
                    texture: previous,
                    count: batch_count,
                    traits: batch_traits,
                    backdrop: previous_backdrop,
                    opaque: previous_opaque,
                    interior: previous_interior,
                    ..
                } = &mut batch.kind
                && *previous == texture
                && *previous_backdrop == backdrop
                && *previous_opaque == opaque
                && *previous_interior == interior
            {
                *batch_count += count;
                batch_traits.0 &= traits.0;
                return;
            }
        }
        self.batches.push(Batch {
            perspective: self.perspective,
            kind: BatchKind::Paint {
                texture,
                start,
                count,
                traits,
                backdrop,
                opaque,
                interior,
            },
            clip: self.clip,
            fade: self.fade,
        });
    }

    /// The wallpaper with full-screen translucent fills folded in: each fill maps a pixel p to
    /// p * (1 - a) + c * a, so together they are p * m + k, drawn in one pass instead of one
    /// full-screen layer each. Strips keep gradients' products of colour and alpha exact.
    fn folded_quad(&mut self, rect: Rect, texture: GLuint, scrims: &[Scrim], opaque: bool) {
        const STRIPS: usize = 16;
        let fold = |t: f32| {
            let (mut m, mut k) = ([1f32; 3], [0f32; 3]);
            for scrim in scrims {
                let color = scrim.at(t);
                for i in 0..3 {
                    m[i] *= 1. - color[3];
                    k[i] = k[i] * (1. - color[3]) + color[i] * color[3];
                }
            }
            (m, k)
        };
        let start = self.quads();
        for strip in 0..STRIPS {
            let rows = [strip, strip + 1].map(|row| row as f32 / STRIPS as f32);
            for t in rows {
                let (m, k) = fold(t);
                self.vertices.extend([0., 1.].map(|x| PaintVertex {
                    position: [rect.x + x * rect.w, rect.y + t * rect.h],
                    uv: [x, t],
                    color: [m[0], m[1], m[2], 1.],
                    shape: [k[0], k[1], k[2], 0.],
                    params: [-2., 0.],
                }));
            }
        }
        let opaque = opaque && self.fade.is_none();
        let traits = Traits(Traits::FOLDED);
        self.paint_batch(start, traits, texture, None, opaque, false);
    }

    fn text_setting(&self, rect: Rect, style: TextStyle, centered: bool) -> Setting {
        Setting {
            style,
            // Keep layout logical, but use the same pixel-sized em for metrics and outlines.
            size: physical_font_size(
                style.size,
                self.stats.viewport.text_scale(),
                self.stats.font_size_snapping,
            ),
            width: rect.w,
            height: rect.h,
            centered,
            soft: self.stats.multisample_samples <= 1,
        }
    }

    /// Text can overhang its layout box. Once a run exists its vertices give a tighter
    /// horizontal bound, including baseline snapping and analytic fringe in physical pixels.
    pub fn damage_bounds(&self, command: &Draw) -> Option<Rect> {
        let mut bounds = crate::damage::bounds(command)?;
        if let Draw::Text(text, rect, style, _, centered) = command {
            let setting = self.text_setting(*rect, *style, *centered);
            if let Some(run) = self.text.find(setting.key(text), text, &setting)
                && let Some([left, right, offset]) = run.extent
            {
                let sx = self.stats.viewport.width as f32 / 1920.;
                let padding = (2. + offset * (0.5 + 2. * self.text_embolden.abs())) / sx.max(0.001);
                bounds.x = rect.x + left - padding;
                bounds.w = right - left + 2. * padding;
            }
        }
        Some(bounds)
    }

    fn text(&mut self, text: &SmallStr, rect: Rect, style: TextStyle, tint: Color, centered: bool) {
        let setting = self.text_setting(rect, style, centered);
        let size = setting.size;
        self.stats.max_logical_font_px = self.stats.max_logical_font_px.max(size);
        self.stats.max_physical_font_px = self
            .stats
            .max_physical_font_px
            .max(size * self.stats.viewport.text_scale());
        let padded = rect.inset(-size);
        if padded.x + padded.w < 0.
            || padded.y + padded.h < 0.
            || padded.x > 1920.
            || padded.y > 1080.
            || self.clip.is_some_and(|clip| {
                padded.x + padded.w < clip.x
                    || padded.y + padded.h < clip.y
                    || padded.x > clip.x + clip.w
                    || padded.y > clip.y + clip.h
            })
        {
            return;
        }
        let key = setting.key(text);
        let run = self.text.prepare(key, text, &setting, self.frame);
        self.stats.missing_glyphs += run.missing;
        self.stats.glyph_failures += run.failures;
        if run.meshes.is_empty() {
            return;
        }
        let indices: i32 = run.meshes.iter().map(|mesh| mesh.indices).sum();
        self.stats.text_triangles += indices as usize / 3;
        let program = self.text_program(setting.soft);
        self.batches.push(Batch {
            perspective: self.perspective,
            kind: BatchKind::Text {
                run: key,
                size,
                origin: [rect.x, rect.y],
                tint,
                program,
            },
            clip: self.clip,
            fade: self.fade,
        });
    }

    fn image(&mut self, path: &SmallStr, rect: Rect, radius: f32, contain: bool, tint: Color) {
        self.folded_image(path, rect, radius, contain, tint, &[]);
    }

    fn folded_image(
        &mut self,
        path: &SmallStr,
        rect: Rect,
        radius: f32,
        contain: bool,
        tint: Color,
        scrims: &[Scrim],
    ) {
        if path.ends_with(".lvec") {
            self.vector_image(path, rect, contain, tint);
            return;
        }
        let frame = self.frame;
        if !self.textures.contains_key(path.as_str()) {
            let started = Instant::now();
            let image = crate::preload::take(path)
                .flatten()
                .or_else(|| crate::preload::decode(path, crate::preload::Kind::Image));
            if image.is_none() {
                eprintln!("Artwork {path}: unreadable image");
            }
            self.insert_texture(path.clone(), image);
            self.stats.image_load_ms += started.elapsed().as_secs_f64() * 1000.;
        }
        let Some(Some(texture)) = self.textures.get_mut(path.as_str()) else {
            self.stats.missing_images += 1;
            return;
        };
        texture.frame = frame;
        let (id, size) = (texture.id, [texture.width, texture.height]);
        let opaque = texture.opaque && tint[3] >= 1.;
        self.placed_image(id, size, opaque, rect, radius, contain, tint, scrims);
    }

    #[allow(clippy::too_many_arguments)]
    fn placed_image(
        &mut self,
        id: GLuint,
        size: [u32; 2],
        opaque: bool,
        mut rect: Rect,
        radius: f32,
        contain: bool,
        tint: Color,
        scrims: &[Scrim],
    ) {
        if contain {
            let [width, height] = size.map(|size| size as f32);
            let scale = (rect.w / width).min(rect.h / height);
            let w = width * scale;
            let h = height * scale;
            rect = Rect::new(rect.x + (rect.w - w) / 2., rect.y + (rect.h - h) / 2., w, h);
        }
        if scrims.is_empty() {
            // Square images take the plain texture path already: no edge distance to spare.
            let hole = if opaque {
                self.fill_interior(rect, radius).map(Hole::Opaque)
            } else if radius > 0. {
                self.translucent_interior(rect, radius)
            } else {
                None
            };
            self.gradient_quad(
                rect,
                [0., 0., 1., 1.],
                plain_radius(radius),
                0.,
                [tint; 2],
                id,
                None,
                hole,
            );
        } else {
            self.folded_quad(rect, id, scrims, opaque);
        }
    }

    /// Edges on whole drawable pixels. The TV scales its 1080p graphics plane up 2x, which
    /// turns a half-covered edge pixel into a soft 2-pixel band; whole pixels stay crisp.
    /// LUMA_SNAP=0 keeps logical positions (for comparison).
    fn snap(&self, rect: Rect) -> Rect {
        snap_rect(rect, self.stats.viewport.scale)
    }

    fn vector_image(&mut self, path: &SmallStr, mut rect: Rect, contain: bool, tint: Color) {
        if rect.w <= 0. || rect.h <= 0. {
            return;
        }
        let scale = self.stats.viewport.scale;
        let started = Instant::now();
        if !self.vectors.contains_key(path.as_str()) {
            self.load_vector(path.clone());
            self.stats.vector_load_ms += started.elapsed().as_secs_f64() * 1000.;
        }
        let mesh = self.vectors.get(path.as_str()).and_then(Option::as_ref);
        let Some(mesh) = mesh else {
            self.stats.missing_images += 1;
            return;
        };
        if contain {
            let scale = (rect.w / mesh.width).min(rect.h / mesh.height);
            let width = mesh.width * scale;
            let height = mesh.height * scale;
            rect = Rect::new(
                rect.x + (rect.w - width) / 2.,
                rect.y + (rect.h - height) / 2.,
                width,
                height,
            );
        }
        // Logos keep their size; only their placement moves onto the pixel grid.
        let snapped = snap_rect(rect, scale);
        rect = Rect::new(snapped.x, snapped.y, rect.w, rect.h);
        let clip = if let Some(clip) = self.clip {
            let x = rect.x.max(clip.x);
            let y = rect.y.max(clip.y);
            Rect::new(
                x,
                y,
                (rect.x + rect.w).min(clip.x + clip.w).max(x) - x,
                (rect.y + rect.h).min(clip.y + clip.h).max(y) - y,
            )
        } else {
            rect
        };
        if clip.w <= 0. || clip.h <= 0. {
            return;
        }
        self.stats.vector_triangles += mesh.indices as usize / 3;
        self.batches.push(Batch {
            perspective: self.perspective,
            kind: BatchKind::Vector {
                path: path.clone(),
                rect,
                tint,
            },
            clip: {
                if self.perspective[2] != 0. {
                    self.clip
                } else {
                    Some(clip)
                }
            },
            fade: self.fade,
        });
    }

    /// Upload decoded card artwork when it arrives, or on first draw if input got there first.
    pub fn prepare_app_image(&mut self, image: &Arc<crate::app_artwork::Artwork>) {
        if let Some(icon) = self.icons.get_mut(image.key.as_str())
            && icon.owner.as_ptr() == Arc::as_ptr(image)
        {
            return;
        }
        // The same widget picture can arrive again under its old key.
        if let Some(pixels) = image.pixels.take() {
            let pixels = crate::pixels::Pixels::from(pixels);
            let icon = Icon {
                texture: texture(pixels.width, pixels.height, pixels.bytes(), pixels.opaque),
                owner: Arc::downgrade(image),
            };
            self.icons.insert(image.key.as_str().into(), icon);
        }
    }

    fn app_image(
        &mut self,
        image: &Arc<crate::app_artwork::Artwork>,
        rect: Rect,
        radius: f32,
        tint: Color,
    ) {
        self.prepare_app_image(image);
        let Some(Icon { texture, .. }) = self.icons.get(image.key.as_str()) else {
            return;
        };
        if image.key.starts_with("widget-image:") {
            let (id, size) = (texture.id, [texture.width, texture.height]);
            let opaque = texture.opaque && tint[3] >= 1.;
            self.placed_image(id, size, opaque, rect, radius, true, tint, &[]);
            return;
        }
        let scale =
            (rect.w * 0.68 / texture.width as f32).min(rect.h * 0.68 / texture.height as f32);
        let w = texture.width as f32 * scale;
        let h = texture.height as f32 * scale;
        let id = texture.id;
        self.gradient_quad(
            rect,
            [
                0.5 - rect.w / (2. * w),
                0.5 - rect.h / (2. * h),
                0.5 + rect.w / (2. * w),
                0.5 + rect.h / (2. * h),
            ],
            radius,
            0.,
            [tint; 2],
            id,
            Some(image.backdrop),
            if tint[3] >= 1. {
                self.fill_interior(rect, radius).map(Hole::Opaque)
            } else {
                self.translucent_interior(rect, radius)
            },
        );
    }

    /// A logical damage rect in drawable pixels ([x, y, width, height], origin bottom-left),
    /// grown to whole pixels.
    pub fn damage_pixels(rect: Rect, width: u32, height: u32) -> [i32; 4] {
        let viewport = Viewport::new(Size::new(width, height));
        let sx = viewport.width as f32 / 1920.;
        let sy = viewport.height as f32 / 1080.;
        let x0 = (viewport.x as f32 + rect.x.max(0.) * sx).floor() as i32;
        let x1 = (viewport.x as f32 + (rect.x + rect.w).min(1920.) * sx).ceil() as i32;
        let y0 = (viewport.y as f32 + (1080. - (rect.y + rect.h).min(1080.)) * sy).floor() as i32;
        let y1 = (viewport.y as f32 + (1080. - rect.y.max(0.)) * sy).ceil() as i32;
        if x1 <= x0 || y1 <= y0 {
            // No change still names, clears and redraws one pixel inside the drawable. An empty
            // or off-surface region left the driver nothing to preserve: Mali presented black.
            return [viewport.x, viewport.y, 1, 1];
        }
        [x0, y0, x1 - x0, y1 - y0]
    }

    /// The logical area drawable pixels from `damage_pixels` cover. Grown to whole pixels it
    /// can exceed the original logical damage; commands are culled against this area, so none
    /// that paints into the cleared pixels is skipped.
    pub fn damage_area(pixels: [i32; 4], width: u32, height: u32) -> Rect {
        let viewport = Viewport::new(Size::new(width, height));
        let sx = viewport.width as f32 / 1920.;
        let sy = viewport.height as f32 / 1080.;
        let [x, y, w, h] = pixels;
        Rect::new(
            (x - viewport.x) as f32 / sx,
            1080. - (y + h - viewport.y) as f32 / sy,
            w as f32 / sx,
            h as f32 / sy,
        )
    }

    /// Prepares first-use work for a scene without drawing it (text layout and glyph
    /// outlines, logo meshes, images), e.g. another page while the screen is idle, so its
    /// first appearance does not pay for it. The visible frame's statistics stay unchanged.
    pub fn prepare(&mut self, commands: &[Draw], width: u32, height: u32) {
        let stats = self.stats.clone();
        self.build(commands, width, height, None);
        self.vertices.clear();
        self.batches.clear();
        {
            self.perspective = [0.; 3];
        }
        self.stats = stats;
    }

    /// Cache a bounded, prefiltered backdrop once per wallpaper, not once per surface/frame.
    /// Wallpaper-only sampling avoids framebuffer feedback and works with partial redraw on GLES2.
    fn glass_backdrop(&mut self, path: &str) -> GLuint {
        let started = Instant::now();
        let key =
            SmallStr::from(crate::glass_backdrop::sidecar_path(Path::new(path)).to_string_lossy());
        if !self.textures.contains_key(key.as_str()) {
            // Shipped assets and new uploads prepare this off the SDL thread. Keep the
            // exact legacy path for older uploads, missing/corrupt sidecars and A/B checks.
            let prepared = (std::env::var("LUMA_GLASS_PRECOMPUTED").as_deref() != Ok("0"))
                .then(|| match crate::preload::take(&key) {
                    Some(image) => image,
                    None => crate::preload::decode(&key, crate::preload::Kind::GlassAtlas),
                })
                .flatten();
            self.stats.glass_precomputed_loads += usize::from(prepared.is_some());
            let atlas = prepared.or_else(|| {
                let image = image::open(path).ok()?;
                self.stats.glass_runtime_prepares += 1;
                Some(crate::glass_backdrop::prepare(image).into())
            });
            self.insert_texture(key.clone(), atlas);
            self.stats.glass_prepare_ms += started.elapsed().as_secs_f64() * 1000.;
        }
        match self.textures.get_mut(key.as_str()) {
            Some(Some(texture)) => {
                texture.frame = self.frame;
                texture.id
            }
            _ => self.white.id,
        }
    }

    /// Lays out the scene into vertices and batches; commands entirely outside `area` are
    /// skipped.
    fn build(&mut self, commands: &[Draw], width: u32, height: u32, area: Option<Rect>) {
        self.stats = RenderStats::new(Size::new(width, height));
        // Captures can bind a single-sample FBO even when the actual TV window
        // is multisampled, so query the active target rather than assume.
        let mut samples = 0;
        unsafe { gl::GetIntegerv(gl::SAMPLES, &mut samples) };
        self.stats.multisample_samples = samples.max(0) as u32;
        if samples > 1 {
            self.stats.font_antialiasing = "multisample vector coverage";
        }
        self.frame += 1;
        self.vertices.clear();
        self.batches.clear();
        self.clip = None;
        self.fade = None;
        let mut index = 0;
        while index < commands.len() {
            let command = &commands[index];
            index += 1;
            if profile_skip(command) {
                continue;
            }
            if let Some(path) = plain_wallpaper(command)
                && self.clip.is_none()
                && self.fade.is_none()
            {
                let mut scrims = Vec::new();
                while let Some(next) = commands.get(index) {
                    if profile_skip(next) {
                        index += 1;
                    } else if let Some(scrim) = Scrim::of(next) {
                        scrims.push(scrim);
                        index += 1;
                    } else {
                        break;
                    }
                }
                if !scrims.is_empty() {
                    let screen = Rect::new(0., 0., 1920., 1080.);
                    self.folded_image(path, screen, 0., false, [1.; 4], &scrims);
                    continue;
                }
            }
            // Outside the damage the scissor would discard it anyway; skip its layout too.
            if let Some(area) = area
                && let Some(bounds) = self.damage_bounds(command)
                && !crate::damage::intersects(area, bounds)
            {
                continue;
            }
            // Likewise outside the clip, e.g. list rows scrolled out of view: the scissor
            // discards their pixels, but submitting them still costs CPU time per draw.
            if let (Some(clip), Some(bounds)) = (self.clip, crate::damage::bounds(command))
                && !crate::damage::intersects(clip.inset(-2.), bounds)
            {
                continue;
            }
            match command {
                Draw::Glass(rect, radius, tint) => {
                    let split = self
                        .glass_split
                        .filter(|_| self.fade.is_none())
                        .and_then(|texture| Some((texture, self.glass_core(*rect, *radius)?)));
                    match split {
                        // Rims and the baked core in one draw of the glass program.
                        Some((texture, core)) => {
                            self.gradient_quad(
                                *rect,
                                [0., 0., 1., 1.],
                                *radius,
                                -1000.,
                                [*tint; 2],
                                texture,
                                None,
                                Some(
                                    self.opaque_cover(commands.get(index))
                                        .map_or(Hole::Interior(core), |cover| {
                                            Hole::CoveredGlass(core, cover)
                                        }),
                                ),
                            );
                            self.merge_glass_core();
                        }
                        None => self.quad(
                            *rect,
                            [0., 0., 1., 1.],
                            *radius,
                            -1000.,
                            *tint,
                            self.white.id,
                        ),
                    }
                }
                // A border's coverage is exactly zero more than its width (plus the
                // filter) inside the edge.
                Draw::Shape(rect, radius, border, color) => self.gradient_quad(
                    *rect,
                    [0., 0., 1., 1.],
                    *radius,
                    *border,
                    [*color; 2],
                    self.white.id,
                    None,
                    if *border > 0. {
                        Some(Hole::Skip(self.snap(*rect).inset(radius + border + 2.)))
                    } else {
                        self.translucent_interior(*rect, *radius)
                    },
                ),
                Draw::RoundedGradient(rect, radius, top, bottom) => self.gradient_quad(
                    *rect,
                    [0., 0., 1., 1.],
                    *radius,
                    0.,
                    [*top, *bottom],
                    self.white.id,
                    None,
                    self.translucent_interior(*rect, *radius),
                ),
                Draw::Shadow(rect, radius, blur, color) => {
                    let hole = self.cover_after(&commands[index..], *rect).map(Hole::Skip);
                    match self.shadow_texture(rect.inset(-*blur), *radius, *blur) {
                        // The same coverage, read instead of computed per fragment.
                        Some(texture) => self.gradient_quad(
                            rect.inset(-*blur),
                            [0., 0., 1., 1.],
                            -1.,
                            0.,
                            [*color; 2],
                            texture,
                            None,
                            hole,
                        ),
                        None => self.gradient_quad(
                            rect.inset(-*blur),
                            [0., 0., 1., 1.],
                            *radius,
                            -*blur,
                            [*color; 2],
                            self.white.id,
                            None,
                            hole,
                        ),
                    }
                }
                Draw::Text(text, rect, size, color, centered) => {
                    self.text(text, *rect, *size, *color, *centered)
                }
                Draw::Image(path, rect, radius, contain) => {
                    self.image(path, *rect, *radius, *contain, [1.; 4])
                }
                Draw::TintedImage(path, rect, radius, contain, tint) => {
                    self.image(path, *rect, *radius, *contain, *tint)
                }
                Draw::AppImage(image, rect, radius, tint) => {
                    self.app_image(image, *rect, *radius, *tint)
                }
                Draw::Clip(clip) => self.clip = *clip,
                Draw::EdgeFade(fade) => self.fade = *fade,
                Draw::Perspective(p) => self.perspective = *p,
            }
        }
    }

    /// Draws the scene. With `damage` (drawable pixels from `damage_pixels`), only those pixels
    /// are cleared and drawn; commands entirely outside them are skipped, and the rest of the
    /// back buffer keeps its earlier contents.
    pub fn render(&mut self, commands: &[Draw], width: u32, height: u32, damage: Option<[i32; 4]>) {
        let area = damage.map(|pixels| Self::damage_area(pixels, width, height));
        let started = Instant::now();
        let mut backdrops = commands.iter().filter_map(|draw| match draw {
            Draw::Image(path, rect, _, false) if full_screen(rect) => Some((path.as_str(), 1.)),
            Draw::TintedImage(path, rect, _, false, tint) if full_screen(rect) => {
                Some((path.as_str(), tint[3]))
            }
            _ => None,
        });
        let first = backdrops.next();
        let second = backdrops.next();
        let has_glass = commands.iter().any(|draw| matches!(draw, Draw::Glass(..)));
        let glass_enabled = has_glass
            && self.info.fragment_highp
            && std::env::var("LUMA_GLASS").as_deref() != Ok("0");
        // Glass is prepared before build(), which starts this frame's stats afresh: count its
        // loads from zero here and carry them over below.
        self.stats.glass_prepare_ms = 0.;
        self.stats.glass_precomputed_loads = 0;
        self.stats.glass_runtime_prepares = 0;
        let glass_a = if glass_enabled {
            first
                .map(|(path, _)| self.glass_backdrop(path))
                .unwrap_or(self.white.id)
        } else {
            self.white.id
        };
        let glass_b = if glass_enabled {
            second
                .map(|(path, _)| self.glass_backdrop(path))
                .unwrap_or(glass_a)
        } else {
            glass_a
        };
        // Resting glass over a single backdrop: bake its interior once, then split glass draws.
        self.glass_split = (glass_enabled
            && second.is_none()
            && glass_a != self.white.id
            && self.glass_bake_program != 0)
            .then(|| self.bake_glass_interior(glass_a, width, height))
            .flatten();
        let prepared = (
            self.stats.glass_prepare_ms,
            self.stats.glass_precomputed_loads,
            self.stats.glass_runtime_prepares,
        );
        self.build(commands, width, height, area);
        (
            self.stats.glass_prepare_ms,
            self.stats.glass_precomputed_loads,
            self.stats.glass_runtime_prepares,
        ) = prepared;
        self.stats.glass_surfaces = commands
            .iter()
            .filter(|draw| matches!(draw, Draw::Glass(..)))
            .count();
        self.stats.glass_backdrop_sampling = glass_enabled;
        let Viewport {
            x: vx,
            y: vy,
            width: vw,
            height: vh,
            scale,
        } = self.stats.viewport;
        if let Some([_, _, w, h]) = damage {
            self.stats.redrawn_fraction = f64::from(w * h) / f64::from((width * height).max(1));
        }
        // Only changes reach the driver: each state call costs real time on the TV.
        let mut scissor_state: Option<Option<[i32; 4]>> = None;
        let mut scissor = |area: Option<[i32; 4]>| unsafe {
            if scissor_state == Some(area) {
                return;
            }
            let enabled = scissor_state.flatten().is_some();
            scissor_state = Some(area);
            match area {
                Some([x, y, w, h]) => {
                    if !enabled {
                        gl::Enable(gl::SCISSOR_TEST);
                    }
                    gl::Scissor(x, y, w.max(0), h.max(0));
                }
                None => gl::Disable(gl::SCISSOR_TEST),
            }
        };
        unsafe {
            gl::Viewport(0, 0, width as i32, height as i32);
            scissor(damage);
            gl::ClearColor(0.04, 0.04, 0.05, 1.);
            if self.transparent {
                gl::ClearColor(0., 0., 0., 0.);
            }
            gl::Clear(gl::COLOR_BUFFER_BIT);
            gl::Viewport(vx, vy, vw, vh);
            if self.vao != 0 {
                gl::BindVertexArray(self.vao);
            }
            gl::BindBuffer(gl::ARRAY_BUFFER, self.buffer);
            let vertices = bytes_of(&self.vertices);
            gl::BufferData(
                gl::ARRAY_BUFFER,
                vertices.len() as isize,
                vertices.as_ptr().cast(),
                gl::DYNAMIC_DRAW,
            );
            self.index_quads();
            let size = Size::new(width, height);
            if self.paint_size != Some(size) {
                let aa = 1. / scale.max(0.01);
                gl::UseProgram(self.program);
                gl::Uniform1f(uniform_location(self.program, c"u_aa".as_ptr()), aa);
                gl::Uniform1i(uniform_location(self.program, c"u_glass_a".as_ptr()), 1);
                gl::Uniform1i(uniform_location(self.program, c"u_glass_b".as_ptr()), 2);
                if let Some(p) = &self.paint_programs {
                    for program in [p.glass, p.glass_rim] {
                        gl::UseProgram(program);
                        gl::Uniform2f(
                            uniform_location(program, c"u_drawable".as_ptr()),
                            width as f32,
                            height as f32,
                        );
                    }
                    gl::Uniform1i(uniform_location(p.glass_rim, c"u_glass_a".as_ptr()), 1);
                    for program in [p.glass_rim, p.shape, p.app_shape] {
                        gl::UseProgram(program);
                        gl::Uniform1f(uniform_location(program, c"u_aa".as_ptr()), aa);
                    }
                }
                self.paint_size = Some(size);
            }
            let mix = second.map_or(0., |(_, alpha)| alpha);
            if self.glass_uniforms != Some((glass_enabled, mix)) {
                gl::UseProgram(self.program);
                gl::Uniform1i(
                    uniform_location(self.program, c"u_glass_enabled".as_ptr()),
                    i32::from(glass_enabled),
                );
                gl::Uniform1f(uniform_location(self.program, c"u_glass_mix".as_ptr()), mix);
                self.glass_uniforms = Some((glass_enabled, mix));
            }
            gl::ActiveTexture(gl::TEXTURE1);
            gl::BindTexture(gl::TEXTURE_2D, glass_a);
            gl::ActiveTexture(gl::TEXTURE2);
            gl::BindTexture(gl::TEXTURE_2D, glass_b);
            gl::ActiveTexture(gl::TEXTURE0);
            let mut paint_bound = false;
            let mut active_paint = 0;
            let mut mesh_state = MeshState::default();
            let mut blending = true;
            let mut bound_texture = 0;
            // u_app of the paint program (it keeps its value across program switches).
            let mut app_uniform: Option<bool> = None;
            let meshes = [self.vector_program]
                .into_iter()
                .chain(self.text_programs.into_iter().flatten());
            for batch in &self.batches {
                if self.applied_perspective != Some(batch.perspective) {
                    let [x, y, k] = batch.perspective;
                    for program in meshes.clone().chain([self.program]) {
                        gl::UseProgram(program);
                        gl::Uniform3f(
                            uniform_location(program, c"u_perspective".as_ptr()),
                            x,
                            y,
                            k,
                        );
                    }
                    self.applied_perspective = Some(batch.perspective);
                    paint_bound = false;
                    mesh_state.program = 0;
                }
                if self.applied_fade != Some(batch.fade) {
                    // The same cheap alpha mask applies to shapes, textures,
                    // icons and text; the unmasked wallpaper remains beneath.
                    let fade = batch.fade.unwrap_or([0., 0., 0., 0.]);
                    for program in meshes.clone().chain([self.program]) {
                        gl::UseProgram(program);
                        gl::Uniform4f(
                            uniform_location(program, c"u_edge_fade".as_ptr()),
                            fade[0],
                            fade[1],
                            fade[2],
                            fade[3],
                        );
                    }
                    self.applied_fade = Some(batch.fade);
                    paint_bound = false;
                    mesh_state.program = 0;
                }
                let clip = batch.clip.map(|clip| {
                    [
                        vx + (clip.x * vw as f32 / 1920.).round() as i32,
                        vy + ((1080. - clip.y - clip.h) * vh as f32 / 1080.).round() as i32,
                        (clip.w * vw as f32 / 1920.).round() as i32,
                        (clip.h * vh as f32 / 1080.).round() as i32,
                    ]
                });
                scissor(match (clip, damage) {
                    (Some(a), Some(b)) => Some(intersect(a, b)),
                    (a, b) => a.or(b),
                });
                match &batch.kind {
                    BatchKind::Paint {
                        texture,
                        start,
                        count,
                        traits,
                        backdrop,
                        opaque,
                        interior,
                    } => {
                        if *opaque == blending {
                            if *opaque {
                                gl::Disable(gl::BLEND);
                            } else {
                                gl::Enable(gl::BLEND);
                            }
                            blending = !*opaque;
                        }
                        let program = self
                            .paint_programs
                            .as_ref()
                            .filter(|_| {
                                // Tilted cards use the main paint program, which
                                // receives the same projection as text and vectors.
                                if batch.perspective[2] != 0. {
                                    return false;
                                }
                                batch.fade.is_none()
                            })
                            .map_or(self.program, |programs| {
                                let selected = programs.select(
                                    *traits,
                                    *interior,
                                    backdrop.is_some(),
                                    self.program,
                                );
                                if *texture == self.white.id
                                    && (selected == programs.tinted || selected == programs.texture)
                                {
                                    programs.flat
                                } else {
                                    selected
                                }
                            });
                        // The glass program assumes a baked frame: one backdrop, glass on.
                        let program = if self.glass_split.is_none()
                            && self
                                .paint_programs
                                .as_ref()
                                .is_some_and(|p| p.glass_rim == program)
                        {
                            self.program
                        } else {
                            program
                        };
                        if !paint_bound || active_paint != program {
                            gl::UseProgram(program);
                            active_paint = program;
                        }
                        if !paint_bound && self.paint_array != 0 {
                            // The paint attributes, recorded once: one bind after a mesh.
                            gl::BindVertexArray(self.paint_array);
                            mesh_state.vertex_array = None;
                            mesh_state.program = 0;
                            paint_bound = true;
                        }
                        if !paint_bound {
                            mesh_state.program = 0;
                            bind_paint(self.buffer, self.quad_indices);
                            paint_bound = true;
                        }
                        if bound_texture != *texture {
                            gl::BindTexture(gl::TEXTURE_2D, *texture);
                            bound_texture = *texture;
                        }
                        if program == self.program && app_uniform != Some(backdrop.is_some()) {
                            gl::Uniform1i(
                                uniform_location(self.program, c"u_app".as_ptr()),
                                i32::from(backdrop.is_some()),
                            );
                            app_uniform = Some(backdrop.is_some());
                        }
                        if let Some(stops) = backdrop {
                            for (name, rgb) in
                                [(c"u_app_top", stops[0]), (c"u_app_bottom", stops[1])]
                            {
                                gl::Uniform3f(
                                    uniform_location(program, name.as_ptr()),
                                    rgb[0] as f32 / 255.,
                                    rgb[1] as f32 / 255.,
                                    rgb[2] as f32 / 255.,
                                );
                            }
                        }
                        gl::DrawElements(
                            gl::TRIANGLES,
                            *count as i32 * 6,
                            gl::UNSIGNED_SHORT,
                            (*start * 6 * size_of::<u16>()) as *const _,
                        );
                    }
                    BatchKind::Vector { .. } | BatchKind::Text { .. } if !blending => {
                        gl::Enable(gl::BLEND);
                        blending = true;
                    }
                    _ => {}
                }
                match &batch.kind {
                    BatchKind::Paint { .. } => {}
                    BatchKind::Vector { path, rect, tint } => {
                        let Some(mesh) = self.vectors.get(path.as_str()).and_then(Option::as_ref)
                        else {
                            continue;
                        };
                        self.draw_mesh(
                            &mut mesh_state,
                            self.vector_program,
                            mesh,
                            [rect.w / mesh.width, rect.h / mesh.height, rect.x, rect.y],
                            *tint,
                            None,
                        );
                        paint_bound = false;
                    }
                    BatchKind::Text {
                        run,
                        size,
                        origin,
                        tint,
                        program,
                    } => {
                        let Some(run) = self.text.run(*run).filter(|_| *program != 0) else {
                            continue;
                        };
                        let soft = self.text_programs[1] == Some(*program);
                        let size = size * vh as f32 / 1080.;
                        for mesh in &run.meshes {
                            self.draw_mesh(
                                &mut mesh_state,
                                *program,
                                mesh,
                                [1., 1., origin[0], origin[1]],
                                *tint,
                                soft.then(|| embolden(size, self.text_embolden)),
                            );
                        }
                        paint_bound = false;
                    }
                }
            }
            if !blending {
                gl::Enable(gl::BLEND);
            }
            if self.vertex_arrays {
                gl::BindVertexArray(self.vao);
            }
            gl::Disable(gl::SCISSOR_TEST);
        }
        self.icons.retain(|_, icon| icon.owner.strong_count() > 0);
        // Keep the current scene, evict old full-resolution wallpapers before memory grows.
        if self.texture_bytes > TEXTURE_BUDGET {
            let ages = self
                .textures
                .iter()
                .filter_map(|(path, texture)| Some((texture.as_ref()?.frame, path.clone())));
            for path in oldest(ages, self.frame) {
                if self.texture_bytes <= TEXTURE_BUDGET {
                    break;
                }
                if let Some(Some(texture)) = self.textures.remove(path.as_str()) {
                    self.texture_bytes -= texture.bytes();
                }
            }
        }
        self.text.trim(self.frame);
        let text = self.text.size();
        self.stats.cached_glyphs = text.glyphs;
        self.stats.glyph_geometry_bytes = text.glyph_bytes;
        self.stats.cached_text_runs = text.runs;
        self.stats.text_geometry_bytes = text.run_bytes;
        self.stats.glyph_tessellations = std::mem::take(&mut self.text.outlined);
        self.stats.glyph_ms = std::mem::take(&mut self.text.outline_ms);
        self.stats.vector_meshes = self.vectors.values().flatten().count();
        self.stats.vector_bytes = self.vector_bytes;
        let icons: usize = self.icons.values().map(|icon| icon.texture.bytes()).sum();
        self.stats.artwork_bytes = self.texture_bytes + icons + self.vector_bytes;
        self.stats.draw_calls = self.batches.len();
        self.stats.cpu_submission_ms = started.elapsed().as_secs_f64() * 1000.;
    }

    /// Gives up everything the last `prepare` did not use and that can be loaded again. Artwork
    /// of installed apps stays: only the GPU has it.
    pub fn release(&mut self) {
        let frame = self.frame;
        self.text.release(frame);
        self.textures.retain(|_, texture| {
            texture
                .as_ref()
                .is_none_or(|texture| texture.frame == frame)
        });
        self.textures.shrink_to_fit();
        self.texture_bytes = self.textures.values().flatten().map(Texture::bytes).sum();
        self.vertices = Vec::new();
        self.batches = Vec::new();
    }

    /// Extends the shared index buffer to this frame's quads: 0 1 2, 2 1 3 for each.
    fn index_quads(&mut self) {
        let needed = self.quads();
        if needed <= self.indexed_quads {
            return;
        }
        let quads = needed.next_power_of_two().clamp(256, MAX_QUADS);
        let indices: Vec<u16> = (0..quads as u16)
            .flat_map(|quad| [0, 1, 2, 2, 1, 3].map(|corner| quad * 4 + corner))
            .collect();
        let bytes = bytes_of(&indices);
        // Bound as an array: the element binding belongs to whichever vertex array is active.
        unsafe {
            gl::BindBuffer(gl::ARRAY_BUFFER, self.quad_indices);
            gl::BufferData(
                gl::ARRAY_BUFFER,
                bytes.len() as isize,
                bytes.as_ptr().cast(),
                gl::STATIC_DRAW,
            );
        }
        self.indexed_quads = quads;
    }

    fn draw_mesh(
        &self,
        state: &mut MeshState,
        program: GLuint,
        mesh: &vector::Mesh,
        transform: [f32; 4],
        tint: Color,
        embolden: Option<f32>,
    ) {
        let viewport = self.stats.viewport;
        let scale = [
            viewport.width as f32 / 1920.,
            viewport.height as f32 / 1080.,
        ];
        unsafe {
            if state.program != program {
                gl::UseProgram(program);
                state.program = program;
            }
            if mesh.vertex_array != 0 {
                if state.vertex_array != Some(mesh.vertex_array) {
                    gl::BindVertexArray(mesh.vertex_array);
                    state.vertex_array = Some(mesh.vertex_array);
                }
            } else {
                if self.vertex_arrays && state.vertex_array.is_some() {
                    gl::BindVertexArray(self.vao);
                    state.vertex_array = None;
                }
                mesh.bind();
            }
            let [x, y, z, w] = transform;
            gl::Uniform4f(
                uniform_location(program, c"u_transform".as_ptr()),
                x,
                y,
                z,
                w,
            );
            let known = if program == self.vector_program {
                &mut state.vector
            } else {
                &mut state.text
            };
            if known.scale != Some(scale) {
                gl::Uniform2f(
                    uniform_location(program, c"u_pixel_scale".as_ptr()),
                    scale[0],
                    scale[1],
                );
                known.scale = Some(scale);
            }
            if known.tint != Some(tint) {
                let [r, g, b, a] = tint;
                gl::Uniform4f(uniform_location(program, c"u_tint".as_ptr()), r, g, b, a);
                known.tint = Some(tint);
            }
            if let Some(embolden) = embolden
                && known.embolden != Some(embolden)
            {
                gl::Uniform1f(uniform_location(program, c"u_embolden".as_ptr()), embolden);
                known.embolden = Some(embolden);
            }
            gl::DrawElements(
                gl::TRIANGLES,
                mesh.indices,
                gl::UNSIGNED_SHORT,
                std::ptr::null(),
            );
        }
    }

    pub fn stats(&self) -> &RenderStats {
        &self.stats
    }

    pub fn screenshot(&self, path: &Path, width: u32, height: u32) -> Result<(), String> {
        self.read_image(width, height)?
            .save(path)
            .map_err(|e| e.to_string())
    }

    fn read_image(&self, width: u32, height: u32) -> Result<image::RgbaImage, String> {
        let mut pixels = vec![0; width as usize * height as usize * 4];
        unsafe {
            gl::ReadPixels(
                0,
                0,
                width as i32,
                height as i32,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                pixels.as_mut_ptr().cast(),
            );
        }
        let mut image = image::RgbaImage::from_raw(width, height, pixels)
            .ok_or("Invalid framebuffer dimensions")?;
        image::imageops::flip_vertical_in_place(&mut image);
        Ok(image)
    }

    /// Capture the authored TV surface, independent of desktop HiDPI/window limits.
    pub fn capture(&mut self, commands: &[Draw], path: &Path) -> Result<RenderStats, String> {
        let size = Size::HD;
        self.offscreen(commands, size, |renderer| {
            renderer.screenshot(path, size.width, size.height)
        })
        .map(|((), stats)| stats)
    }

    /// The scene's pixels, upright, for the companion page's app tiles and live preview. Encoding happens
    /// elsewhere so the SDL thread only pays for drawing and reading back.
    pub fn capture_rgba(
        &mut self,
        commands: &[Draw],
        size: Size,
    ) -> Result<image::RgbaImage, String> {
        let stats = self.stats.clone();
        let result = self.offscreen(commands, size, |renderer| {
            renderer.read_image(size.width, size.height)
        });
        // A capture must not replace the statistics of the frames the TV shows.
        self.stats = stats;
        result.map(|(image, _)| image)
    }

    fn offscreen<T>(
        &mut self,
        commands: &[Draw],
        size: Size,
        read: impl FnOnce(&Self) -> Result<T, String>,
    ) -> Result<(T, RenderStats), String> {
        if size.width > self.info.max_texture_size
            || size.height > self.info.max_texture_size
            || size.width > self.info.max_viewport[0] as u32
            || size.height > self.info.max_viewport[1] as u32
        {
            return Err(format!(
                "Capture {}x{} exceeds GPU limits: {}px texture, {:?} viewport",
                size.width, size.height, self.info.max_texture_size, self.info.max_viewport
            ));
        }
        let image = texture(size.width, size.height, &[], false);
        let mut framebuffer = 0;
        unsafe {
            gl::GenFramebuffers(1, &mut framebuffer);
            gl::BindFramebuffer(gl::FRAMEBUFFER, framebuffer);
            gl::FramebufferTexture2D(
                gl::FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_2D,
                image.id,
                0,
            );
            if gl::CheckFramebufferStatus(gl::FRAMEBUFFER) != gl::FRAMEBUFFER_COMPLETE {
                gl::BindFramebuffer(gl::FRAMEBUFFER, 0);
                gl::DeleteFramebuffers(1, &framebuffer);
                return Err("Screenshot framebuffer is incomplete".into());
            }
        }
        self.render(commands, size.width, size.height, None);
        let stats = self.stats.clone();
        let result = read(self);
        unsafe {
            gl::BindFramebuffer(gl::FRAMEBUFFER, 0);
            gl::DeleteFramebuffers(1, &framebuffer);
        }
        result.map(|value| (value, stats))
    }

    /// Verification aid (LUMA_DAMAGE_VERIFY=1): compares the window's back buffer after a
    /// partial redraw with the same scene drawn in full offscreen at the window's sample count.
    /// Returns the pixels differing by more than 16 in a channel, and the largest difference.
    pub fn verify_window(
        &mut self,
        commands: &[Draw],
        width: u32,
        height: u32,
        save: Option<&Path>,
    ) -> (usize, u8) {
        let (w, h) = (width as i32, height as i32);
        let length = width as usize * height as usize * 4;
        let mut window = vec![0u8; length];
        let mut full = vec![0u8; length];
        let samples = self.stats.multisample_samples as i32;
        let stats = self.stats.clone();
        let mut framebuffers = [0; 2];
        let mut renderbuffers = [0; 2];
        unsafe {
            gl::BindFramebuffer(gl::FRAMEBUFFER, 0);
            gl::ReadPixels(
                0,
                0,
                w,
                h,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                window.as_mut_ptr().cast(),
            );
            gl::GenFramebuffers(2, framebuffers.as_mut_ptr());
            gl::GenRenderbuffers(2, renderbuffers.as_mut_ptr());
            gl::BindRenderbuffer(gl::RENDERBUFFER, renderbuffers[0]);
            if samples > 1 {
                gl::RenderbufferStorageMultisample(gl::RENDERBUFFER, samples, gl::RGBA8, w, h);
            } else {
                gl::RenderbufferStorage(gl::RENDERBUFFER, gl::RGBA8, w, h);
            }
            gl::BindRenderbuffer(gl::RENDERBUFFER, renderbuffers[1]);
            gl::RenderbufferStorage(gl::RENDERBUFFER, gl::RGBA8, w, h);
            for (framebuffer, renderbuffer) in framebuffers.into_iter().zip(renderbuffers) {
                gl::BindFramebuffer(gl::FRAMEBUFFER, framebuffer);
                gl::FramebufferRenderbuffer(
                    gl::FRAMEBUFFER,
                    gl::COLOR_ATTACHMENT0,
                    gl::RENDERBUFFER,
                    renderbuffer,
                );
            }
            gl::BindFramebuffer(gl::FRAMEBUFFER, framebuffers[0]);
        }
        self.render(commands, width, height, None);
        unsafe {
            gl::BindFramebuffer(gl::READ_FRAMEBUFFER, framebuffers[0]);
            gl::BindFramebuffer(gl::DRAW_FRAMEBUFFER, framebuffers[1]);
            gl::BlitFramebuffer(0, 0, w, h, 0, 0, w, h, gl::COLOR_BUFFER_BIT, gl::NEAREST);
            gl::BindFramebuffer(gl::FRAMEBUFFER, framebuffers[1]);
            gl::ReadPixels(
                0,
                0,
                w,
                h,
                gl::RGBA,
                gl::UNSIGNED_BYTE,
                full.as_mut_ptr().cast(),
            );
            gl::BindFramebuffer(gl::FRAMEBUFFER, 0);
            gl::DeleteFramebuffers(2, framebuffers.as_ptr());
            gl::DeleteRenderbuffers(2, renderbuffers.as_ptr());
        }
        self.stats = stats;
        let mut differing = 0;
        let mut largest = 0;
        for (a, b) in window
            .as_chunks::<4>()
            .0
            .iter()
            .zip(full.as_chunks::<4>().0)
        {
            let difference = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
            largest = largest.max(difference);
            differing += usize::from(difference > 16);
        }
        if let Some(stem) = save.filter(|_| differing > 0) {
            for (name, pixels) in [("window", window), ("full", full)] {
                if let Some(image) = image::RgbaImage::from_raw(width, height, pixels) {
                    let image = image::imageops::flip_vertical(&image);
                    let _ = image.save(stem.with_extension(format!("{name}.png")));
                }
            }
        }
        (differing, largest)
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            if let Some(baked) = self.glass_interior.take() {
                gl::DeleteFramebuffers(1, &baked.framebuffer);
                gl::DeleteTextures(1, &baked.texture);
            }
            if self.glass_bake_program != 0 {
                gl::DeleteProgram(self.glass_bake_program);
            }
            gl::DeleteBuffers(1, &self.buffer);
            gl::DeleteBuffers(1, &self.quad_indices);
            gl::DeleteProgram(self.program);
            gl::DeleteProgram(self.vector_program);
            for program in self.text_programs.into_iter().flatten() {
                gl::DeleteProgram(program);
            }
            if self.vao != 0 {
                gl::DeleteVertexArrays(1, &self.vao);
            }
            if self.paint_array != 0 {
                gl::DeleteVertexArrays(1, &self.paint_array);
            }
        }
    }
}

fn shadow_mask(quad: Rect, radius: f32, blur: f32, scale: f32, width: u32, height: u32) -> Vec<u8> {
    // As paint.frag: v_shape.zw is the quad's half size, the box is that minus blur.
    let (hx, hy) = (quad.w / 2. - blur, quad.h / 2. - blur);
    let r = radius.min(hx.min(hy));
    let coverage = |qx: f32, qy: f32| {
        let (ox, oy) = (qx.max(0.), qy.max(0.));
        let d = (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.) - r;
        let t = ((d + blur) / (2. * blur)).clamp(0., 1.);
        ((1. - t * t * (3. - 2. * t)) * 255.).round() as u8
    };
    // The coverage is symmetric about both centre lines: compute one quarter (plus the
    // centre row and column of odd sizes) and mirror it.
    let (w, h) = (width as usize, height as usize);
    let mut pixels = vec![255u8; w * h];
    for row in 0..h.div_ceil(2) {
        let y = -quad.h / 2. + (row as f32 + 0.5) / scale;
        let qy = y.abs() - hy + r;
        for column in 0..w.div_ceil(2) {
            let x = -quad.w / 2. + (column as f32 + 0.5) / scale;
            let qx = x.abs() - hx + r;
            let value = coverage(qx, qy);
            // Past this column the distance depends only on y, or the
            // rounded coverage has already saturated at full opacity.
            if value == 255 || qx <= qy.min(0.) {
                if value != 255 {
                    pixels[row * w + column..row * w + w - column].fill(value);
                }
                break;
            }
            pixels[row * w + column] = value;
            pixels[row * w + w - 1 - column] = value;
        }
        let mirror = h - 1 - row;
        if mirror != row {
            pixels.copy_within(row * w..(row + 1) * w, mirror * w);
        }
    }
    pixels
}

fn texture(width: u32, height: u32, pixels: &[u8], opaque: bool) -> Texture {
    let mut texture = upload_texture(width, height, pixels, false);
    texture.opaque = opaque;
    texture
}

fn upload_texture(width: u32, height: u32, pixels: &[u8], coverage: bool) -> Texture {
    let mut id = 0;
    unsafe {
        gl::GenTextures(1, &mut id);
        gl::BindTexture(gl::TEXTURE_2D, id);
        gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
        gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
        gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
        gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);
        if coverage {
            // Preserve the original white RGB and filtered coverage in alpha.
            for channel in [
                gl::TEXTURE_SWIZZLE_R,
                gl::TEXTURE_SWIZZLE_G,
                gl::TEXTURE_SWIZZLE_B,
            ] {
                gl::TexParameteri(gl::TEXTURE_2D, channel, gl::ONE as i32);
            }
            gl::TexParameteri(gl::TEXTURE_2D, gl::TEXTURE_SWIZZLE_A, gl::RED as i32);
        }
        gl::TexImage2D(
            gl::TEXTURE_2D,
            0,
            if coverage { gl::R8 } else { gl::RGBA } as i32,
            width as i32,
            height as i32,
            0,
            if coverage { gl::RED } else { gl::RGBA },
            gl::UNSIGNED_BYTE,
            if pixels.is_empty() {
                std::ptr::null()
            } else {
                pixels.as_ptr().cast()
            },
        );
    }
    Texture {
        id,
        width,
        height,
        frame: 0,
        opaque: false,
    }
}

fn gl_string(name: GLenum) -> String {
    unsafe {
        let value = gl::GetString(name);
        if value.is_null() {
            "unknown".into()
        } else {
            CStr::from_ptr(value.cast()).to_string_lossy().into_owned()
        }
    }
}

fn compile(kind: GLenum, source: &str) -> Result<GLuint, String> {
    let source = CString::new(source).map_err(|e| e.to_string())?;
    unsafe {
        let shader = gl::CreateShader(kind);
        gl::ShaderSource(shader, 1, &source.as_ptr(), std::ptr::null());
        gl::CompileShader(shader);
        let mut success = 0;
        gl::GetShaderiv(shader, gl::COMPILE_STATUS, &mut success);
        if success == 0 {
            let mut log = vec![0u8; 4096];
            let mut len = 0;
            gl::GetShaderInfoLog(shader, log.len() as i32, &mut len, log.as_mut_ptr().cast());
            gl::DeleteShader(shader);
            return Err(format!(
                "Shader compilation: {}",
                String::from_utf8_lossy(&log[..len as usize])
            ));
        }
        Ok(shader)
    }
}

/// The text program, with or without an antialiasing fringe (see text.vert).
fn link_text(prefixes: &[String; 2], soft: bool) -> Result<GLuint, String> {
    let [vertex, fragment] = prefixes;
    let fringe = if soft { "#define FRINGE\n" } else { "" };
    link(
        &[vertex, fringe, include_str!("shaders/text.vert")].concat(),
        &[fragment, fringe, include_str!("shaders/text.frag")].concat(),
        &[c"a_glyph", c"a_edge"],
    )
}

/// Where linked program binaries are kept between launches (webOS only): compiling the
/// shaders is a large part of Luma's startup on TV GPUs.
static PROGRAM_CACHE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_program_cache(directory: PathBuf) {
    let _ = PROGRAM_CACHE.set(directory);
}

/// The cache file for these sources on this exact driver; any change misses the cache.
fn program_cache_file(vertex: &str, fragment: &str, attributes: &[&CStr]) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let directory = PROGRAM_CACHE.get()?;
    if !gl::ProgramBinary::is_loaded() || !gl::GetProgramBinary::is_loaded() {
        return None;
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for name in [gl::VENDOR, gl::RENDERER, gl::VERSION] {
        gl_string(name).hash(&mut hasher);
    }
    (vertex, fragment, attributes).hash(&mut hasher);
    Some(directory.join(format!("{:016x}.bin", hasher.finish())))
}

fn load_program_binary(file: &Path) -> Option<GLuint> {
    let bytes = std::fs::read(file).ok()?;
    let format = GLenum::from_le_bytes(bytes.get(..4)?.try_into().ok()?);
    let binary = &bytes[4..];
    unsafe {
        let program = gl::CreateProgram();
        gl::ProgramBinary(program, format, binary.as_ptr().cast(), binary.len() as i32);
        let mut success = 0;
        gl::GetProgramiv(program, gl::LINK_STATUS, &mut success);
        if success == 0 {
            // A driver update or a damaged file: compile from source instead.
            gl::DeleteProgram(program);
            let _ = std::fs::remove_file(file);
            return None;
        }
        Some(program)
    }
}

fn save_program_binary(program: GLuint, file: &Path) {
    unsafe {
        let mut length = 0;
        gl::GetProgramiv(program, gl::PROGRAM_BINARY_LENGTH, &mut length);
        if length <= 0 {
            return;
        }
        let mut binary = vec![0u8; length as usize];
        let mut written = 0;
        let mut format = 0;
        gl::GetProgramBinary(
            program,
            length,
            &mut written,
            &mut format,
            binary.as_mut_ptr().cast(),
        );
        if written <= 0 {
            return;
        }
        binary.truncate(written as usize);
        let mut bytes = format.to_le_bytes().to_vec();
        bytes.extend_from_slice(&binary);
        // Write beside, then rename: a crash never leaves a truncated binary in place.
        let partial = file.with_extension("partial");
        if file
            .parent()
            .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
            && std::fs::write(&partial, bytes).is_ok()
        {
            let _ = std::fs::rename(&partial, file);
        }
    }
}

fn link(vertex: &str, fragment: &str, attributes: &[&CStr]) -> Result<GLuint, String> {
    let cache = program_cache_file(vertex, fragment, attributes);
    if let Some(program) = cache.as_deref().and_then(load_program_binary) {
        return Ok(program);
    }
    let program = link_source(vertex, fragment, attributes)?;
    if let Some(file) = cache {
        save_program_binary(program, &file);
    }
    Ok(program)
}

fn link_source(vertex: &str, fragment: &str, attributes: &[&CStr]) -> Result<GLuint, String> {
    let vertex = compile(gl::VERTEX_SHADER, vertex)?;
    let fragment = match compile(gl::FRAGMENT_SHADER, fragment) {
        Ok(fragment) => fragment,
        Err(error) => {
            unsafe {
                gl::DeleteShader(vertex);
            }
            return Err(error);
        }
    };
    unsafe {
        let program = gl::CreateProgram();
        gl::AttachShader(program, vertex);
        gl::AttachShader(program, fragment);
        for (index, name) in attributes.iter().enumerate() {
            gl::BindAttribLocation(program, index as u32, name.as_ptr());
        }
        if PROGRAM_CACHE.get().is_some() && gl::ProgramParameteri::is_loaded() {
            gl::ProgramParameteri(
                program,
                gl::PROGRAM_BINARY_RETRIEVABLE_HINT,
                gl::TRUE as i32,
            );
        }
        gl::LinkProgram(program);
        gl::DeleteShader(vertex);
        gl::DeleteShader(fragment);
        let mut success = 0;
        gl::GetProgramiv(program, gl::LINK_STATUS, &mut success);
        if success == 0 {
            let mut log = vec![0u8; 4096];
            let mut len = 0;
            gl::GetProgramInfoLog(program, log.len() as i32, &mut len, log.as_mut_ptr().cast());
            gl::DeleteProgram(program);
            return Err(format!(
                "Shader linking: {}",
                String::from_utf8_lossy(&log[..len as usize])
            ));
        }
        Ok(program)
    }
}

#[cfg(test)]
mod shadow_tests {
    use super::*;

    #[test]
    fn compact_mask_matches_individual_texels() {
        for (width, height) in [(1, 1), (2, 17), (65, 64), (314, 199), (1876, 279)] {
            for scale in [0.75, 1., 2.] {
                let quad = Rect::new(0., 0., width as f32 / scale, height as f32 / scale);
                for (radius, blur) in [(0., 1.), (19.2, 22.), (60., 34.)] {
                    let mask = shadow_mask(quad, radius, blur, scale, width, height);
                    let hx = quad.w / 2. - blur;
                    let hy = quad.h / 2. - blur;
                    let r = radius.min(hx.min(hy));
                    for (index, &alpha) in mask.iter().enumerate() {
                        let x = index as u32 % width;
                        let y = index as u32 / width;
                        let x = -quad.w / 2. + (x.min(width - 1 - x) as f32 + 0.5) / scale;
                        let y = -quad.h / 2. + (y.min(height - 1 - y) as f32 + 0.5) / scale;
                        let (qx, qy) = (x.abs() - hx + r, y.abs() - hy + r);
                        let (ox, oy) = (qx.max(0.), qy.max(0.));
                        let distance = (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.) - r;
                        let t = ((distance + blur) / (2. * blur)).clamp(0., 1.);
                        assert_eq!(alpha, ((1. - t * t * (3. - 2. * t)) * 255.).round() as u8);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod paint_program_tests {
    use super::*;

    #[test]
    fn core_strips_draw_each_exposed_pixel_once() {
        let core = [0., 0., 8., 6.];
        for covered in [[2., 1., 6., 4.], [0., 1., 7., 6.], core] {
            let visible: Vec<_> = strips(core, covered).collect();
            for y in 0..6 {
                for x in 0..8 {
                    let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                    let contains = |[l, t, r, b]: [f32; 4]| l <= x && x < r && t <= y && y < b;
                    assert_eq!(
                        visible.iter().filter(|r| contains(**r)).count(),
                        usize::from(!contains(covered))
                    );
                }
            }
        }
    }

    fn quad(color: Color, radius: f32, border: f32) -> Traits {
        Traits::of(radius, border, &[color; 2])
    }

    #[test]
    fn translucent_interiors_and_app_edges_take_short_shaders() {
        let programs = PaintPrograms {
            flat: 10,
            folded: 11,
            shadow: 12,
            texture: 1,
            tinted: 2,
            shape: 3,
            app: 4,
            app_shape: 5,
            glass: 6,
            glass_rim: 7,
        };
        let faded = [1., 1., 1., 0.4];
        // A translucent interior needs no edge distance: texture times colour.
        assert_eq!(programs.select(quad(faded, 12., 0.), true, false, 9), 2);
        assert_eq!(programs.select(quad([1.; 4], 12., 0.), true, false, 9), 1);
        assert_eq!(programs.select(quad(faded, 12., 0.), true, true, 9), 4);
        // Its rounded edge keeps the coverage, now also for app artwork.
        assert_eq!(programs.select(quad(faded, 12., 0.), false, false, 9), 3);
        assert_eq!(programs.select(quad(faded, 12., 0.), false, true, 9), 5);
        // Glass (border -1000) and its merged baked core (-2000) take the glass program
        // (render() keeps the general one without a bake); a lone core its own program.
        assert_eq!(programs.select(quad(faded, 12., -1000.), false, true, 9), 7);
        let merged = Traits(quad(faded, 12., -1000.).0 & quad(faded, 12., -2000.).0);
        assert_eq!(programs.select(merged, false, false, 9), 7);
        assert_eq!(programs.select(quad(faded, 12., -1000.), true, false, 9), 6);
        // Shadow coverage and folded wallpapers use the corresponding paint formulas.
        assert_eq!(programs.select(quad(faded, 12., -8.), false, false, 9), 12);
        assert_eq!(programs.select(quad(faded, -2., 0.), false, false, 9), 11);
        // Never delete GL programs without a context.
        std::mem::forget(programs);
    }
}
