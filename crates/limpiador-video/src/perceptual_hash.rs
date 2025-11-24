/*!
# Perceptual Hashing

Implements perceptual hashing (pHash) for video frames to detect similar content.
*/

use image::{DynamicImage, GenericImageView, Luma};
use img_hash::{HasherConfig, ImageHash};

/// Perceptual hasher for images
pub struct PerceptualHasher {
    hash_size: u32,
}

impl PerceptualHasher {
    /// Create a new perceptual hasher
    pub fn new(hash_size: u32) -> Self {
        Self { hash_size }
    }

    /// Compute perceptual hash of an image
    pub fn hash_image(&self, image: &DynamicImage) -> u64 {
        let hasher = HasherConfig::new()
            .hash_size(self.hash_size, self.hash_size)
            .to_hasher();

        let hash = hasher.hash_image(image);

        // Convert ImageHash to u64
        // For simplicity, we'll use the first 64 bits
        self.image_hash_to_u64(&hash)
    }

    /// Convert ImageHash to u64 for easier comparison
    fn image_hash_to_u64(&self, hash: &ImageHash) -> u64 {
        let bytes = hash.as_bytes();
        let mut result: u64 = 0;

        // Take first 8 bytes (64 bits)
        for (i, &byte) in bytes.iter().take(8).enumerate() {
            result |= (byte as u64) << (i * 8);
        }

        result
    }

    /// Calculate Hamming distance between two hashes
    pub fn hamming_distance(&self, hash1: u64, hash2: u64) -> u32 {
        (hash1 ^ hash2).count_ones()
    }

    /// Calculate similarity score (0.0 = identical, 1.0 = completely different)
    pub fn similarity_score(&self, hash1: u64, hash2: u64) -> f64 {
        let distance = self.hamming_distance(hash1, hash2);
        distance as f64 / 64.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hamming_distance() {
        let hasher = PerceptualHasher::new(16);
        assert_eq!(hasher.hamming_distance(0b1010, 0b1010), 0);
        assert_eq!(hasher.hamming_distance(0b1010, 0b0101), 4);
    }

    #[test]
    fn test_similarity_score() {
        let hasher = PerceptualHasher::new(16);
        assert_eq!(hasher.similarity_score(0b1010, 0b1010), 0.0);
        assert!(hasher.similarity_score(0b1010, 0b0101) > 0.0);
    }
}
