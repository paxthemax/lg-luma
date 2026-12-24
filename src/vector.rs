//! Static triangle meshes in GPU memory: precompiled SVG artwork and laid out text.
use gl::types::{GLenum, GLint, GLuint};
use luma_vector_geometry::mesh;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether meshes get their own vertex array object (GLES 3 or desktop core). The renderer
/// decides once its context exists.
static VERTEX_ARRAYS: AtomicBool = AtomicBool::new(false);

pub fn use_vertex_arrays(enabled: bool) {
    VERTEX_ARRAYS.store(enabled, Ordering::Relaxed);
}

/// What one vertex holds, as the matching vertex shader reads it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// Text on a multisampled target: outline position and glyph origin.
    Text,
    /// Text with an antialiasing fringe: also the edge offset and coverage.
    SoftText,
    /// Artwork: position, edge offset and coverage, colour (see `mesh`).
    Artwork,
}

type Attribute = (GLint, GLenum, u8, usize);

impl Layout {
    pub const fn stride(self) -> usize {
        match self {
            Self::Text => 16,
            Self::SoftText => 28,
            Self::Artwork => mesh::STRIDE,
        }
    }

    /// Components, type, whether normalized, and offset of each attribute from 0 on.
    fn attributes(self) -> &'static [Attribute] {
        const POSITIONS: Attribute = (4, gl::FLOAT, gl::FALSE, 0);
        match self {
            Self::Text => &[POSITIONS],
            Self::SoftText => &[POSITIONS, (3, gl::FLOAT, gl::FALSE, 16)],
            Self::Artwork => &[
                (2, gl::FLOAT, gl::FALSE, 0),
                (3, gl::SHORT, gl::FALSE, 8),
                (4, gl::UNSIGNED_SHORT, gl::TRUE, 16),
            ],
        }
    }
}

/// The most attributes any program here or the paint program uses.
const ATTRIBUTES: u32 = 5;

pub struct Mesh {
    layout: Layout,
    buffer: GLuint,
    index_buffer: GLuint,
    /// The buffers' attribute setup, recorded once (0 without vertex array objects):
    /// one bind instead of about ten calls per draw, each costly in TV drivers.
    pub vertex_array: GLuint,
    pub width: f32,
    pub height: f32,
    /// Three per triangle.
    pub indices: i32,
    /// GPU memory of both buffers.
    pub bytes: usize,
}

impl Mesh {
    /// Uploads artwork straight from the mapped file.
    pub fn load(path: &Path) -> Result<Self, String> {
        let file = luma_glyph_pack::Bytes::map(path)
            .map_err(|e| format!("Vector artwork {}: {e}", path.display()))?;
        let artwork = mesh::parse(&file)
            .ok_or_else(|| format!("Invalid vector artwork: {}", path.display()))?;
        let mut mesh = Self::upload(Layout::Artwork, artwork.vertices, artwork.indices);
        (mesh.width, mesh.height) = (artwork.width, artwork.height);
        Ok(mesh)
    }

    /// `indices` are native-endian u16, all below the vertex count.
    pub fn upload(layout: Layout, vertices: &[u8], indices: &[u8]) -> Self {
        let (mut buffer, mut index_buffer, mut vertex_array) = (0, 0, 0);
        unsafe {
            let mut previous: GLint = 0;
            let arrays = VERTEX_ARRAYS.load(Ordering::Relaxed);
            if arrays {
                gl::GetIntegerv(gl::VERTEX_ARRAY_BINDING, &mut previous);
                gl::GenVertexArrays(1, &mut vertex_array);
                gl::BindVertexArray(vertex_array);
            }
            gl::GenBuffers(1, &mut buffer);
            gl::GenBuffers(1, &mut index_buffer);
            bind(layout, buffer, index_buffer);
            for (target, data) in [
                (gl::ARRAY_BUFFER, vertices),
                (gl::ELEMENT_ARRAY_BUFFER, indices),
            ] {
                gl::BufferData(
                    target,
                    data.len() as isize,
                    data.as_ptr().cast(),
                    gl::STATIC_DRAW,
                );
            }
            if arrays {
                gl::BindVertexArray(previous as GLuint);
            }
        }
        Self {
            layout,
            buffer,
            index_buffer,
            vertex_array,
            width: 1.,
            height: 1.,
            indices: (indices.len() / 2) as i32,
            bytes: vertices.len() + indices.len(),
        }
    }

    /// Binds the buffers and attributes for contexts without vertex array objects.
    pub fn bind(&self) {
        unsafe { bind(self.layout, self.buffer, self.index_buffer) };
    }
}

unsafe fn bind(layout: Layout, buffer: GLuint, index_buffer: GLuint) {
    unsafe {
        gl::BindBuffer(gl::ARRAY_BUFFER, buffer);
        gl::BindBuffer(gl::ELEMENT_ARRAY_BUFFER, index_buffer);
        let attributes = layout.attributes();
        for (index, &(size, kind, normalized, offset)) in (0..).zip(attributes) {
            gl::EnableVertexAttribArray(index);
            gl::VertexAttribPointer(
                index,
                size,
                kind,
                normalized,
                layout.stride() as GLint,
                offset as *const _,
            );
        }
        for index in attributes.len() as u32..ATTRIBUTES {
            gl::DisableVertexAttribArray(index);
        }
    }
}

impl Drop for Mesh {
    fn drop(&mut self) {
        unsafe {
            if self.vertex_array != 0 {
                gl::DeleteVertexArrays(1, &self.vertex_array);
            }
            gl::DeleteBuffers(1, &self.index_buffer);
            gl::DeleteBuffers(1, &self.buffer);
        }
    }
}
