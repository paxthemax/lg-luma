//! Shared polygon tessellation and drawable-aware boundary coverage.
pub mod mesh;

pub use lyon_tessellation;
use lyon_tessellation::{
    BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
    math::{Point, point},
    path::{Event, Path, iterator::PathIterator},
};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub position: Point,
    pub offset: [f32; 2],
    pub coverage: f32,
}

impl Vertex {
    pub fn midpoint(self, other: Self) -> Self {
        Self {
            position: (self.position + other.position.to_vector()) * 0.5,
            offset: [
                (self.offset[0] + other.offset[0]) * 0.5,
                (self.offset[1] + other.offset[1]) * 0.5,
            ],
            coverage: (self.coverage + other.coverage) * 0.5,
        }
    }
}

/// A filled path: distinct points and the triangles between them.
#[derive(Default)]
pub struct Shape {
    pub points: Vec<Point>,
    pub triangles: Vec<[u32; 3]>,
}

/// The antialiasing band along a shape's outline.
pub struct Fringe {
    /// Per point: half the outward offset to the band's outer edge, in physical pixels. The
    /// inner edge lies as far inward.
    pub offsets: Vec<[f32; 2]>,
    /// Outline edges, as point indices.
    pub boundary: Vec<(u32, u32)>,
}

/// Turns paths into triangles, reusing its working memory from one path to the next.
#[derive(Default)]
pub struct Tessellator {
    fill: FillTessellator,
    geometry: VertexBuffers<Point, u32>,
    mapping: Vec<u32>,
    unique: HashMap<(u32, u32), u32>,
}

impl Tessellator {
    /// The path's interior only: all that a multisampled target needs.
    pub fn fill(&mut self, path: &Path, tolerance: f32, rule: FillRule) -> Result<Shape, String> {
        self.geometry.clear();
        self.mapping.clear();
        self.unique.clear();
        self.fill
            .tessellate_path(
                path,
                &FillOptions::default()
                    .with_tolerance(tolerance)
                    .with_fill_rule(rule),
                &mut BuffersBuilder::new(&mut self.geometry, |vertex: FillVertex| {
                    vertex.position()
                }),
            )
            .map_err(|e| format!("Path tessellation failed: {e:?}"))?;
        if self.geometry.indices.len() > 900_000 {
            return Err("Path exceeds its geometry budget".into());
        }
        let mut points = Vec::with_capacity(self.geometry.vertices.len());
        for p in &self.geometry.vertices {
            // Adding zero turns -0 into 0, which is the same place.
            let key = ((p.x + 0.).to_bits(), (p.y + 0.).to_bits());
            self.mapping
                .push(*self.unique.entry(key).or_insert_with(|| {
                    points.push(*p);
                    points.len() as u32 - 1
                }));
        }
        let mut triangles = Vec::with_capacity(self.geometry.indices.len() / 3);
        for triangle in self.geometry.indices.as_chunks::<3>().0 {
            let [a, b, c] = std::array::from_fn(|i| self.mapping[triangle[i] as usize]);
            let [pa, pb, pc] = [a, b, c].map(|i| points[i as usize]);
            let area = (pb - pa).cross(pc - pa);
            // Positions may be in font em units as well as SVG canvas units.
            if area.abs() < 1e-12 {
                continue;
            }
            triangles.push(if area < 0. { [a, c, b] } else { [a, b, c] });
        }
        Ok(Shape { points, triangles })
    }
}

/// A one-physical-pixel boundary band for targets without multisampling. The caller scales
/// positions in its shader; offsets remain in physical pixels at every density.
pub fn fringe(shape: &Shape, path: &Path, tolerance: f32, rule: FillRule) -> Fringe {
    let Shape { points, triangles } = shape;
    let outline: Vec<_> = path
        .iter()
        .flattened(tolerance)
        .filter_map(|event| match event {
            Event::Line { from, to } => Some((from, to)),
            Event::End {
                last,
                first,
                close: true,
            } => Some((last, first)),
            _ => None,
        })
        .collect();
    let contains = |p: Point| {
        let mut winding = 0i32;
        for &(a, b) in &outline {
            if (a.y <= p.y && b.y > p.y) || (b.y <= p.y && a.y > p.y) {
                let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
                if x > p.x {
                    winding += if b.y > a.y { 1 } else { -1 };
                }
            }
        }
        match rule {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => winding % 2 != 0,
        }
    };
    let mut edges: BTreeMap<(u32, u32), (u32, u32, u32)> = BTreeMap::new();
    for &[a, b, c] in triangles {
        for (a, b) in [(a, b), (b, c), (c, a)] {
            edges
                .entry((a.min(b), a.max(b)))
                .and_modify(|edge| edge.2 += 1)
                .or_insert((a, b, 1));
        }
    }
    let boundary: Vec<_> = edges
        .values()
        .filter(|edge| edge.2 == 1)
        .map(|&(a, b, _)| (a, b))
        .filter(|&(a, b)| {
            // Do not add fringes to unpaired interior T-junctions.
            let (a, b) = (points[a as usize], points[b as usize]);
            let d = b - a;
            let length = d.length();
            if length == 0. {
                return false;
            }
            let midpoint = a + d * 0.5;
            let probe =
                point(d.y / length, -d.x / length).to_vector() * (tolerance * 0.25).max(0.0000001);
            contains(midpoint + probe) != contains(midpoint - probe)
        })
        .collect();
    let mut normals = vec![[0., 0.]; points.len()];
    let mut first_normal = normals.clone();
    for &(a, b) in &boundary {
        let d = points[b as usize] - points[a as usize];
        let length = d.length();
        let n = [d.y / length, -d.x / length];
        for index in [a as usize, b as usize] {
            normals[index][0] += n[0];
            normals[index][1] += n[1];
            first_normal[index] = n;
        }
    }
    for (normal, first) in normals.iter_mut().zip(first_normal) {
        let length = normal[0].hypot(normal[1]);
        if length > 1e-6 {
            let unit = [normal[0] / length, normal[1] / length];
            let miter = 1. / (unit[0] * first[0] + unit[1] * first[1]).max(0.25);
            *normal = [unit[0] * miter, unit[1] * miter];
        }
        *normal = normal.map(|value| value * 0.5);
    }
    Fringe {
        offsets: normals,
        boundary,
    }
}

/// Fill a path and add its boundary band, as separate triangles.
pub fn tessellate(path: &Path, tolerance: f32, rule: FillRule) -> Result<Vec<Vertex>, String> {
    let shape = Tessellator::default().fill(path, tolerance, rule)?;
    let Fringe { offsets, boundary } = fringe(&shape, path, tolerance, rule);
    let vertex = |index: u32, outside: bool| {
        let offset = offsets[index as usize];
        Vertex {
            position: shape.points[index as usize],
            offset: if outside { offset } else { offset.map(|v| -v) },
            coverage: if outside { 0. } else { 1. },
        }
    };
    let mut vertices = Vec::with_capacity(shape.triangles.len() * 3 + boundary.len() * 6);
    for triangle in &shape.triangles {
        vertices.extend(triangle.map(|index| vertex(index, false)));
    }
    for (a, b) in boundary {
        vertices.extend([
            vertex(a, false),
            vertex(a, true),
            vertex(b, false),
            vertex(b, false),
            vertex(a, true),
            vertex(b, true),
        ]);
    }
    if vertices.len() > 1_000_000 {
        return Err("Path exceeds its geometry budget".into());
    }
    Ok(vertices)
}
