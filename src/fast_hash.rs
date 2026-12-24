//! A fast 64-bit hash for in-process keys: frame caches look dozens of them up per frame, and
//! TV CPUs feel SipHash. It mixes with a folded 128-bit product, so every input bit reaches
//! every output bit. Not for untrusted keys, and not stable between versions.
use std::hash::{BuildHasherDefault, Hasher};

const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const FACTOR: u64 = 0xd6e8_feb8_6659_fd93;

#[derive(Clone, Copy)]
pub struct FastHasher(u64);

pub type HashMap<K, V> = std::collections::HashMap<K, V, BuildHasherDefault<FastHasher>>;

impl Default for FastHasher {
    fn default() -> Self {
        Self(SEED)
    }
}

fn fold(a: u64, b: u64) -> u64 {
    let product = u128::from(a) * u128::from(b);
    product as u64 ^ (product >> 64) as u64
}

impl FastHasher {
    pub fn floats(&mut self, values: &[f32]) {
        for pair in values.chunks(2) {
            let second = pair.get(1).map_or(0, |value| value.to_bits());
            self.write_u64(u64::from(pair[0].to_bits()) << 32 | u64::from(second));
        }
    }

    pub fn text(&mut self, text: &str) {
        self.write(text.as_bytes());
        self.write_u64(text.len() as u64);
    }
}

impl Hasher for FastHasher {
    fn write(&mut self, bytes: &[u8]) {
        let (chunks, rest) = bytes.as_chunks();
        for chunk in chunks {
            self.write_u64(u64::from_le_bytes(*chunk));
        }
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.write_u64(u64::from_le_bytes(last));
        }
    }
    fn write_u8(&mut self, value: u8) {
        self.write_u64(value.into());
    }
    fn write_u16(&mut self, value: u16) {
        self.write_u64(value.into());
    }
    fn write_u32(&mut self, value: u32) {
        self.write_u64(value.into());
    }
    fn write_u64(&mut self, value: u64) {
        self.0 = fold(self.0 ^ value, FACTOR).wrapping_add(SEED);
    }
    fn write_usize(&mut self, value: usize) {
        self.write_u64(value as u64);
    }
    fn finish(&self) -> u64 {
        fold(self.0, SEED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_identical_inputs_do_not_collide() {
        let mut seen = std::collections::HashSet::new();
        let mut add = |hash: &dyn Fn(&mut FastHasher)| {
            let mut hasher = FastHasher::default();
            hash(&mut hasher);
            assert!(seen.insert(hasher.finish()));
        };
        for i in 0..4000u32 {
            add(&|h| h.write_u32(i));
            add(&|h| h.floats(&[1., i as f32, 1.]));
            add(&|h| h.floats(&[2., 1., -(i as f32)]));
            add(&|h| h.text(&format!("Row {i}")));
        }
        for length in 1..64 {
            add(&|h| h.text(&"\0".repeat(length)));
        }
    }
}
