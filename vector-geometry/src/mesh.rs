//! LUMAVEC3: artwork laid out exactly as the GPU reads it, so a mapped file is uploaded
//! without decoding or copying it first.
//!
//! ```text
//! "LUMAVEC3"  f32 width  f32 height  u32 indices  u32 vertices
//! vertex[vertices]    f32 x, y;  i16 offset x, y, coverage, 0;  u16 red, green, blue, alpha
//! u16 index[indices]  three per triangle, in drawing order
//! ```
//!
//! Offsets and coverage count in 1/8192 (`EDGE_SCALE`), colours in 1/65535.

pub const HEADER: usize = 24;
pub const STRIDE: usize = 24;
pub const EDGE_SCALE: f32 = 8192.;
const MAGIC: &[u8; 8] = b"LUMAVEC3";

pub struct Mesh<'a> {
    pub width: f32,
    pub height: f32,
    pub vertices: &'a [u8],
    pub indices: &'a [u8],
}

/// Checks everything the GPU relies on. All sizes are bounded before use, also on 32-bit TVs;
/// index 0xffff restarts primitives on GLES and is refused.
pub fn parse(bytes: &[u8]) -> Option<Mesh<'_>> {
    let field = |i: usize| Some(<[u8; 4]>::try_from(bytes.get(8 + 4 * i..12 + 4 * i)?).unwrap());
    let (width, height) = (f32::from_le_bytes(field(0)?), f32::from_le_bytes(field(1)?));
    let indices = u32::from_le_bytes(field(2)?) as usize;
    let vertices = u32::from_le_bytes(field(3)?) as usize;
    if &bytes[..8] != MAGIC
        || !(width.is_finite() && width > 0. && height.is_finite() && height > 0.)
        || !(3..=1_000_000).contains(&indices)
        || !indices.is_multiple_of(3)
        || !(1..=usize::from(u16::MAX)).contains(&vertices)
        || bytes.len() != HEADER + STRIDE * vertices + 2 * indices
    {
        return None;
    }
    let (vertices, indices) = bytes[HEADER..].split_at(STRIDE * vertices);
    let count = vertices.len() / STRIDE;
    indices
        .as_chunks::<2>()
        .0
        .iter()
        .all(|index| usize::from(u16::from_le_bytes([index[0], index[1]])) < count)
        .then_some(Mesh {
            width,
            height,
            vertices,
            indices,
        })
}

/// Packs triangles of (x, y, offset x, y, red, green, blue, alpha, coverage), merging equal
/// vertices and keeping the drawing order.
pub fn encode(width: f32, height: f32, triangles: &[[f32; 9]]) -> Result<Vec<u8>, String> {
    let mut known = std::collections::HashMap::new();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for vertex in triangles {
        let [x, y, offset_x, offset_y, red, green, blue, alpha, coverage] = *vertex;
        let mut packed = [0; STRIDE];
        for (bytes, value) in packed[..8].as_chunks_mut::<4>().0.iter_mut().zip([x, y]) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
        for (bytes, value) in packed[8..14]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip([offset_x, offset_y, coverage])
        {
            let value = (value * EDGE_SCALE).round();
            if !(-32767. ..=32767.).contains(&value) {
                return Err(format!("edge offset {value} is out of range"));
            }
            bytes.copy_from_slice(&(value as i16).to_le_bytes());
        }
        for (bytes, value) in packed[16..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip([red, green, blue, alpha])
        {
            let value = (value * f32::from(u16::MAX)).round() as u16;
            bytes.copy_from_slice(&value.to_le_bytes());
        }
        let next = known.len();
        let index = *known.entry(packed).or_insert_with(|| {
            vertices.extend_from_slice(&packed);
            next
        });
        let index = u16::try_from(index)
            .ok()
            .filter(|index| *index != u16::MAX)
            .ok_or("more than 65535 distinct vertices")?;
        indices.extend_from_slice(&index.to_le_bytes());
    }
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&(triangles.len() as u32).to_le_bytes());
    out.extend_from_slice(&(known.len() as u32).to_le_bytes());
    out.append(&mut vertices);
    out.append(&mut indices);
    match parse(&out) {
        Some(_) => Ok(out),
        None => Err("invalid artwork geometry".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad() -> Vec<[f32; 9]> {
        let corner = |x: f32, y: f32| [x, y, -0.5, 2., 1., 0.5, 0., 0.25, 1.];
        [(0., 0.), (4., 0.), (0., 2.), (0., 2.), (4., 0.), (4., 2.)]
            .map(|(x, y)| corner(x, y))
            .to_vec()
    }

    #[test]
    fn shared_corners_are_stored_once_in_gpu_layout() {
        let bytes = encode(4., 2., &quad()).unwrap();
        let mesh = parse(&bytes).unwrap();
        assert_eq!((mesh.width, mesh.height), (4., 2.));
        assert_eq!(mesh.vertices.len(), 4 * STRIDE);
        assert_eq!(mesh.indices, [0, 0, 1, 0, 2, 0, 2, 0, 1, 0, 3, 0]);
        let second = &mesh.vertices[STRIDE..2 * STRIDE];
        assert_eq!(second[..4], 4f32.to_le_bytes());
        assert_eq!(second[8..10], (-4096i16).to_le_bytes());
        assert_eq!(second[10..12], 16384i16.to_le_bytes());
        assert_eq!(second[12..14], 8192i16.to_le_bytes());
        assert_eq!(second[16..18], [255, 255]);
        assert_eq!(second[22..24], 16384u16.to_le_bytes());
    }

    #[test]
    fn invalid_artwork_is_refused_before_it_reaches_the_gpu() {
        let bytes = encode(4., 2., &quad()).unwrap();
        for length in 0..bytes.len() {
            assert!(parse(&bytes[..length]).is_none());
        }
        for (offset, value) in [
            (0, 0),                 // magic
            (11, 0xff),             // negative width
            (16, 5),                // not whole triangles
            (19, 0xff),             // absurd index count
            (20, 3),                // vertex count disagrees with the length
            (bytes.len() - 2, 4),   // index past the last vertex
            (bytes.len() - 1, 255), // likewise
        ] {
            let mut damaged = bytes.clone();
            damaged[offset] = value;
            assert!(parse(&damaged).is_none(), "byte {offset}");
        }
        assert!(encode(4., 2., &quad()[..4]).is_err());
        assert!(encode(f32::NAN, 2., &quad()).is_err());
    }
}
