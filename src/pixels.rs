//! Decoded RGBA images on their way to the GPU. Large ones come from Luma's decode cache as a
//! file mapping, so uploading a wallpaper copies nothing through the heap.
use image::{DynamicImage, RgbaImage};
use luma_glyph_pack::Bytes;
use std::{io::Write, path::Path};

const MAGIC: &[u8; 8] = b"LUMARGB2";
const HEADER: usize = 32;
/// Enough for a 4K wallpaper, without trusting cache headers any further.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_DIMENSION: u32 = 4096;

pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// Every pixel has alpha 255: an untinted, unfaded draw hides what lies beneath.
    pub opaque: bool,
    data: Bytes,
    start: usize,
}

/// Bytes in a cached image of this size, if it is one the cache accepts.
fn cacheable(width: u32, height: u32) -> Option<usize> {
    let bytes = u64::from(width) * u64::from(height) * 4;
    ((1..=MAX_DIMENSION).contains(&width)
        && (1..=MAX_DIMENSION).contains(&height)
        && bytes <= MAX_BYTES)
        .then_some(bytes as usize)
}

impl Pixels {
    /// The pixels in rows from the top, four bytes each.
    pub fn bytes(&self) -> &[u8] {
        &self.data[self.start..]
    }

    /// Reads a cached image back as a mapping.
    pub fn read(file: &Path) -> Option<Self> {
        let data = Bytes::map(file).ok()?;
        let header = data.get(..HEADER)?;
        let field =
            |i: usize| u32::from_le_bytes(header[8 + 4 * i..12 + 4 * i].try_into().unwrap());
        let (width, height, opaque) = (field(0), field(1), field(2));
        if &header[..8] != MAGIC || opaque > 1 || data.len() != HEADER + cacheable(width, height)? {
            return None;
        }
        Some(Self {
            width,
            height,
            opaque: opaque == 1,
            data,
            start: HEADER,
        })
    }

    /// Writes the image for `read`. False when it is too large or the disk refuses it.
    pub fn write(&self, file: &Path) -> bool {
        if cacheable(self.width, self.height).is_none() {
            return false;
        }
        let mut header = [0; HEADER];
        header[..8].copy_from_slice(MAGIC);
        for (bytes, value) in header[8..20].as_chunks_mut::<4>().0.iter_mut().zip([
            self.width,
            self.height,
            self.opaque.into(),
        ]) {
            bytes.copy_from_slice(&value.to_le_bytes());
        }
        // Write beside, then rename: a crash never leaves a truncated image in place, and a
        // file that is still mapped keeps its contents.
        let partial = file.with_extension("partial");
        let written = std::fs::File::create(&partial)
            .and_then(|mut out| {
                out.write_all(&header)?;
                out.write_all(self.bytes())
            })
            .and_then(|()| std::fs::rename(&partial, file));
        if written.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        written.is_ok()
    }

    /// Brings a mapped image into memory. Workers call this, so that the upload on the SDL
    /// thread never waits for the disk.
    pub fn load(self) -> Self {
        let sum = self
            .data
            .iter()
            .step_by(4096)
            .fold(0u8, |sum, byte| sum.wrapping_add(*byte));
        std::hint::black_box(sum);
        self
    }
}

impl From<RgbaImage> for Pixels {
    fn from(image: RgbaImage) -> Self {
        let (width, height) = image.dimensions();
        let data = image.into_raw();
        Self {
            width,
            height,
            opaque: !data.is_empty() && data.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255),
            data: Bytes::Owned(data),
            start: 0,
        }
    }
}

impl From<DynamicImage> for Pixels {
    fn from(image: DynamicImage) -> Self {
        let DynamicImage::ImageRgb8(image) = image else {
            return image.into_rgba8().into();
        };
        // Photos: widen in place, back to front, rather than hold both layouts at once.
        let (width, height) = image.dimensions();
        let mut data = image.into_raw();
        let count = data.len() / 3;
        data.resize(count * 4, 255);
        for i in (0..count).rev() {
            data.copy_within(3 * i..3 * i + 3, 4 * i);
            data[4 * i + 3] = 255;
        }
        Self {
            width,
            height,
            opaque: count > 0,
            data: Bytes::Owned(data),
            start: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn photos_widen_to_the_same_pixels_as_a_separate_copy() {
        for (width, height) in [(1, 1), (2, 1), (7, 5), (64, 33)] {
            let photo = DynamicImage::ImageRgb8(image::RgbImage::from_fn(width, height, |x, y| {
                image::Rgb([x as u8, y as u8, (x * y) as u8])
            }));
            let pixels = Pixels::from(photo.clone());
            assert_eq!(pixels.bytes(), photo.to_rgba8().as_raw());
            assert!(pixels.opaque);
        }
        let mut icon = RgbaImage::from_pixel(3, 3, image::Rgba([1, 2, 3, 255]));
        assert!(Pixels::from(DynamicImage::ImageRgba8(icon.clone())).opaque);
        icon.get_pixel_mut(2, 2)[3] = 254;
        assert!(!Pixels::from(icon).opaque);
    }

    #[test]
    fn cached_images_read_back_identically_and_damage_is_refused() {
        let file = std::env::temp_dir().join(format!("luma-pixels-{}", std::process::id()));
        for alpha in [255, 9] {
            let image =
                RgbaImage::from_fn(60, 50, |x, y| image::Rgba([x as u8, y as u8, 7, alpha]));
            assert!(Pixels::from(image.clone()).write(&file));
            let read = Pixels::read(&file).unwrap().load();
            assert_eq!((read.width, read.height), image.dimensions());
            assert_eq!(read.opaque, alpha == 255);
            assert_eq!(read.bytes(), image.as_raw());
        }
        let good = std::fs::read(&file).unwrap();
        for (offset, value) in [(0, 0), (8, 0), (8, 61), (15, 255), (16, 2)] {
            let mut damaged = good.clone();
            damaged[offset] = value;
            std::fs::write(&file, damaged).unwrap();
            assert!(Pixels::read(&file).is_none(), "byte {offset}");
        }
        for length in [0, 31, 32, good.len() - 1] {
            std::fs::write(&file, &good[..length]).unwrap();
            assert!(Pixels::read(&file).is_none(), "length {length}");
        }
        std::fs::remove_file(&file).unwrap();
        assert!(!Pixels::from(RgbaImage::new(1, 8192)).write(&file));
        assert_eq!(cacheable(3840, 2160), Some(33_177_600));
    }
}
