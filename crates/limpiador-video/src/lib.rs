/*!
# Video Duplicate and Similarity Detection

Detects duplicate and similar videos using perceptual hashing of video frames.
Supports exact duplicates and videos with different encodings/resolutions.
*/

use limpiador_core::{
    types::{DuplicateGroup, Similarity},
    Error as CoreError, FileEntry, FileSize, Result as CoreResult,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tracing::{debug, info, warn};
use uuid::Uuid;

mod frame_extractor;
mod perceptual_hash;

use frame_extractor::FrameExtractor;
use perceptual_hash::PerceptualHasher;

/// Video file extensions supported
const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "3gp", "ogv",
];

/// Configuration for video similarity detection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoSimilarityConfig {
    /// Similarity threshold (0.0 = identical, 1.0 = completely different)
    pub threshold: f64,
    /// Number of frames to sample per video
    pub frames_per_video: usize,
    /// Skip first N seconds (to avoid intros)
    pub skip_seconds: f64,
    /// Hash size for perceptual hashing
    pub hash_size: u32,
}

impl Default for VideoSimilarityConfig {
    fn default() -> Self {
        Self {
            threshold: 0.15, // 15% difference allowed
            frames_per_video: 5,
            skip_seconds: 5.0,
            hash_size: 16,
        }
    }
}

/// Represents a video file with its perceptual hash
#[derive(Debug, Clone)]
pub struct VideoFingerprint {
    pub path: PathBuf,
    pub file_entry: FileEntry,
    /// Perceptual hashes of sampled frames
    pub frame_hashes: Vec<u64>,
    pub duration_seconds: f64,
    pub width: u32,
    pub height: u32,
    pub codec: String,
}

/// Video similarity finder
pub struct VideoSimilarityFinder {
    config: VideoSimilarityConfig,
    frame_extractor: Arc<FrameExtractor>,
    hasher: Arc<PerceptualHasher>,
}

impl VideoSimilarityFinder {
    /// Create a new video similarity finder
    pub fn new(config: VideoSimilarityConfig) -> Self {
        Self {
            frame_extractor: Arc::new(FrameExtractor::new()),
            hasher: Arc::new(PerceptualHasher::new(config.hash_size)),
            config,
        }
    }

    /// Check if file is a supported video format
    pub fn is_video_file(path: &Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| VIDEO_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
            .unwrap_or(false)
    }

    /// Extract fingerprint from a video file
    pub async fn fingerprint_video(&self, file: &FileEntry) -> CoreResult<VideoFingerprint> {
        let path = &file.path;

        debug!("Extracting fingerprint from video: {}", path.display());

        // Extract video metadata
        let metadata = self
            .frame_extractor
            .get_video_metadata(path)
            .await
            .map_err(|e| CoreError::Other(format!("Failed to get video metadata: {}", e)))?;

        // Extract frames at regular intervals
        let frame_times = self.calculate_sample_times(metadata.duration_seconds);

        let frames = self
            .frame_extractor
            .extract_frames(path, &frame_times)
            .await
            .map_err(|e| CoreError::Other(format!("Failed to extract frames: {}", e)))?;

        // Compute perceptual hash for each frame
        let frame_hashes: Vec<u64> = frames
            .par_iter()
            .map(|frame| self.hasher.hash_image(frame))
            .collect();

        Ok(VideoFingerprint {
            path: path.clone(),
            file_entry: file.clone(),
            frame_hashes,
            duration_seconds: metadata.duration_seconds,
            width: metadata.width,
            height: metadata.height,
            codec: metadata.codec,
        })
    }

    /// Calculate times to sample frames from video
    fn calculate_sample_times(&self, duration: f64) -> Vec<f64> {
        let usable_duration = (duration - self.config.skip_seconds).max(1.0);
        let interval = usable_duration / (self.config.frames_per_video as f64 + 1.0);

        (1..=self.config.frames_per_video)
            .map(|i| self.config.skip_seconds + (i as f64) * interval)
            .collect()
    }

    /// Compare two video fingerprints and return similarity score (0.0 = identical, 1.0 = different)
    pub fn compare_fingerprints(&self, fp1: &VideoFingerprint, fp2: &VideoFingerprint) -> f64 {
        if fp1.frame_hashes.is_empty() || fp2.frame_hashes.is_empty() {
            return 1.0; // Completely different
        }

        // Compare each frame hash pair and average the distances
        let total_distance: u32 = fp1
            .frame_hashes
            .iter()
            .zip(fp2.frame_hashes.iter())
            .map(|(hash1, hash2)| hamming_distance(*hash1, *hash2))
            .sum();

        let num_comparisons = fp1.frame_hashes.len().min(fp2.frame_hashes.len());
        let avg_distance = total_distance as f64 / num_comparisons as f64;

        // Normalize to 0.0-1.0 range (64 bits max difference)
        avg_distance / 64.0
    }

    /// Find duplicate and similar videos
    pub async fn find_similar_videos(
        &self,
        files: Vec<FileEntry>,
    ) -> CoreResult<Vec<DuplicateGroup>> {
        info!("Scanning {} files for videos", files.len());

        // Filter video files
        let video_files: Vec<FileEntry> = files
            .into_iter()
            .filter(|f| Self::is_video_file(&f.path))
            .collect();

        info!("Found {} video files", video_files.len());

        if video_files.is_empty() {
            return Ok(Vec::new());
        }

        // Extract fingerprints for all videos (in parallel)
        let fingerprints: Vec<VideoFingerprint> = video_files
            .into_iter()
            .filter_map(|file| {
                match tokio::runtime::Handle::current().block_on(self.fingerprint_video(&file)) {
                    Ok(fp) => Some(fp),
                    Err(e) => {
                        warn!("Failed to fingerprint {}: {}", file.path.display(), e);
                        None
                    }
                }
            })
            .collect();

        info!("Successfully fingerprinted {} videos", fingerprints.len());

        // Group similar videos
        let groups = self.group_similar_videos(fingerprints)?;

        Ok(groups)
    }

    /// Group similar videos into duplicate groups
    fn group_similar_videos(
        &self,
        fingerprints: Vec<VideoFingerprint>,
    ) -> CoreResult<Vec<DuplicateGroup>> {
        let mut groups: Vec<DuplicateGroup> = Vec::new();
        let mut processed: Vec<bool> = vec![false; fingerprints.len()];

        for i in 0..fingerprints.len() {
            if processed[i] {
                continue;
            }

            let mut group_files = vec![fingerprints[i].file_entry.clone()];
            processed[i] = true;

            // Find all videos similar to this one
            for j in (i + 1)..fingerprints.len() {
                if processed[j] {
                    continue;
                }

                let similarity = self.compare_fingerprints(&fingerprints[i], &fingerprints[j]);

                if similarity <= self.config.threshold {
                    group_files.push(fingerprints[j].file_entry.clone());
                    processed[j] = true;
                }
            }

            // Only create a group if there are duplicates
            if group_files.len() > 1 {
                let total_size: u64 = group_files.iter().map(|f| f.metadata.size.0).sum();
                let largest_size = group_files
                    .iter()
                    .map(|f| f.metadata.size.0)
                    .max()
                    .unwrap_or(0);

                // Sort by size descending
                group_files.sort_by(|a, b| b.metadata.size.0.cmp(&a.metadata.size.0));

                groups.push(DuplicateGroup {
                    id: Uuid::new_v4(),
                    files: group_files,
                    total_size: FileSize(total_size),
                    potential_savings: FileSize(total_size - largest_size),
                    similarity: Similarity::from_percentage(
                        ((1.0 - self.config.threshold) * 100.0) as f32,
                    ),
                });
            }
        }

        // Sort groups by potential savings descending
        groups.sort_by(|a, b| b.potential_savings.0.cmp(&a.potential_savings.0));

        Ok(groups)
    }
}

/// Calculate Hamming distance between two u64 values (number of differing bits)
fn hamming_distance(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hamming_distance() {
        assert_eq!(hamming_distance(0b1010, 0b1010), 0);
        assert_eq!(hamming_distance(0b1010, 0b0101), 4);
        assert_eq!(hamming_distance(0b1111, 0b0000), 4);
    }

    #[test]
    fn test_is_video_file() {
        assert!(VideoSimilarityFinder::is_video_file(Path::new("video.mp4")));
        assert!(VideoSimilarityFinder::is_video_file(Path::new("movie.mkv")));
        assert!(!VideoSimilarityFinder::is_video_file(Path::new(
            "image.jpg"
        )));
        assert!(!VideoSimilarityFinder::is_video_file(Path::new(
            "audio.mp3"
        )));
    }
}
