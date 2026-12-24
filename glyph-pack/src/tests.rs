use super::*;
use ttf_parser::{Face, OutlineBuilder};

#[derive(Default, PartialEq, Debug)]
struct Record(Vec<(u8, Vec<u32>)>);
impl Record {
    fn add(&mut self, tag: u8, values: &[f32]) {
        self.0
            .push((tag, values.iter().map(|v| v.to_bits()).collect()));
    }
}
macro_rules! record {
    ($trait:ident { $($extra:tt)* }) => {
        impl $trait for Record {
            fn move_to(&mut self, x: f32, y: f32) {
                self.add(b'M', &[x, y]);
            }
            fn line_to(&mut self, x: f32, y: f32) {
                self.add(b'L', &[x, y]);
            }
            fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
                self.add(b'Q', &[a, b, x, y]);
            }
            fn close(&mut self) {
                self.add(b'Z', &[]);
            }
            $($extra)*
        }
    };
}
record!(Pen {});
record!(OutlineBuilder {
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        unreachable!("TrueType outlines have no cubic curves");
    }
});

fn hebrew() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../assets/fonts/noto-sans-hebrew.ttf"
    ))
    .unwrap()
}

#[test]
fn every_outline_and_advance_survives_bit_for_bit() {
    let ttf = hebrew();
    let face = Face::parse(&ttf, 0).unwrap();
    let font = Font::new(Bytes::Owned(pack(&ttf).unwrap())).unwrap();
    assert!(font.characters().count() > 100);
    assert_eq!(font.units_per_em(), f32::from(face.units_per_em()));
    assert_eq!(
        font.line(),
        (f32::from(face.ascender()), f32::from(face.descender()))
    );
    let mut scratch = Vec::new();
    for character in font.characters().chain(['\u{1f600}']) {
        let source = face.glyph_index(character).unwrap_or_default();
        let glyph = font.glyph(character);
        assert_eq!(glyph == 0, source.0 == 0, "{character:?}");
        assert_eq!(
            font.advance(glyph),
            f32::from(face.glyph_hor_advance(source).unwrap())
        );
        let (mut expected, mut actual) = (Record::default(), Record::default());
        face.outline_glyph(source, &mut expected);
        font.outline(glyph, &mut scratch, &mut actual).unwrap();
        assert_eq!(actual, expected, "{character:?}");
    }
}

#[test]
fn damaged_files_are_refused_without_panicking() {
    let packed = pack(&hebrew()).unwrap();
    for length in (0..64).chain([packed.len() / 2, packed.len() - 1]) {
        assert!(Font::new(Bytes::Owned(packed[..length].to_vec())).is_err());
    }
    // Flip bytes everywhere: opening or drawing may fail, but must stay in bounds.
    let mut scratch = Vec::new();
    for position in (0..packed.len()).step_by(packed.len() / 120) {
        let mut damaged = packed.clone();
        damaged[position] ^= 0xff;
        if let Ok(font) = Font::new(Bytes::Owned(damaged)) {
            for glyph in 0..=font.characters as u16 {
                font.advance(glyph);
                let _ = font.outline(glyph, &mut scratch, &mut Record::default());
            }
        }
    }
}

#[test]
fn a_mapped_file_reads_like_an_owned_one() {
    let path = std::env::temp_dir().join(format!("luma-glyphs-{}", std::process::id()));
    let packed = pack(&hebrew()).unwrap();
    std::fs::write(&path, &packed).unwrap();
    let mapped = Bytes::map(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(&*mapped, &packed[..]);
    assert_ne!(Font::new(mapped).unwrap().glyph('א'), 0);
    assert!(Font::open(&path).is_err());
}

#[test]
fn contours_may_start_on_and_between_control_points() {
    // A TrueType circle of four control points: every on-curve point is implied.
    let mut circle = vec![1, 4 << 1 | 1, 0];
    circle.extend([0, 20, 0, 19, 20, 0, 19, 0]);
    let mut drawn = Record::default();
    replay(&circle, &mut drawn).unwrap();
    let mut expected = Record::default();
    Pen::move_to(&mut expected, 0., 5.);
    for [a, b, x, y] in [
        [0., 10., 5., 10.],
        [10., 10., 10., 5.],
        [10., 0., 5., 0.],
        [0., 0., 0., 5.],
    ] {
        Pen::quad_to(&mut expected, a, b, x, y);
    }
    Pen::close(&mut expected);
    assert_eq!(drawn, expected);
    for length in 0..circle.len() {
        assert!(replay(&circle[..length], &mut Record::default()).is_none());
    }
}

#[test]
fn ascii_lookups_match_the_search() {
    let font = Font::new(Bytes::Owned(pack(&hebrew()).unwrap())).unwrap();
    for character in (0..0x700).filter_map(char::from_u32) {
        assert_eq!(font.glyph(character), font.search(character));
    }
}
