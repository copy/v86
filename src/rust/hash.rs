use std::collections;
use std::hash::{BuildHasherDefault, Hasher};

// A replacement hash function for the standard library hash function (siphash), which is slower.
// This file is licensed under MIT, see LICENSE.MIT.
// This is the 64-bit variant of FxHasher from rustc-hash (except for write, which is simplified,
// as this project mostly hashes integers).

#[derive(Default)]
pub struct FxHasher(u64);

const K: u64 = 0xF1357AEA2E62A9C5;

impl FxHasher {
    fn add_to_hash(&mut self, i: u64) { self.0 = self.0.wrapping_add(i).wrapping_mul(K) }
}

impl Hasher for FxHasher {
    fn write(&mut self, bytes: &[u8]) {
        let mut chunks = bytes.chunks_exact(8);
        for chunk in &mut chunks {
            self.add_to_hash(u64::from_le_bytes(chunk.try_into().unwrap()))
        }
        let rest = chunks.remainder();
        if !rest.is_empty() {
            let mut last = [0; 8];
            last[..rest.len()].copy_from_slice(rest);
            self.add_to_hash(u64::from_le_bytes(last))
        }
    }
    fn write_u8(&mut self, i: u8) { self.add_to_hash(i as u64) }
    fn write_u16(&mut self, i: u16) { self.add_to_hash(i as u64) }
    fn write_u32(&mut self, i: u32) { self.add_to_hash(i as u64) }
    fn write_u64(&mut self, i: u64) { self.add_to_hash(i) }
    fn write_usize(&mut self, i: usize) { self.add_to_hash(i as u64) }

    // the top bits of a multiplicative hash are the best ones, but hash tables use the bottom bits
    fn finish(&self) -> u64 { self.0.rotate_left(26) }
}

pub type HashMap<K, V> = collections::HashMap<K, V, BuildHasherDefault<FxHasher>>;
pub type HashSet<K> = collections::HashSet<K, BuildHasherDefault<FxHasher>>;
