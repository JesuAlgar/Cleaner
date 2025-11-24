/*!
# Bloom Filter

Filtro probabilístico para optimizar búsquedas de duplicados.
Evita recalcular hashes ya vistos.
*/

use std::collections::HashSet;

/// Bloom filter simple (placeholder - usar librería especializada en producción)
pub struct BloomFilter {
    seen: HashSet<Vec<u8>>,
}

impl BloomFilter {
    pub fn new() -> Self {
        Self {
            seen: HashSet::new(),
        }
    }

    pub fn insert(&mut self, hash: &[u8]) {
        self.seen.insert(hash.to_vec());
    }

    pub fn contains(&self, hash: &[u8]) -> bool {
        self.seen.contains(hash)
    }

    pub fn len(&self) -> usize {
        self.seen.len()
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }
}

impl Default for BloomFilter {
    fn default() -> Self {
        Self::new()
    }
}
