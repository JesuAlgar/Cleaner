/*!
# Audio/Music Duplicate and Similarity Detection

Detects duplicate and similar audio files using metadata analysis and audio fingerprinting.
Supports detecting same songs with different bitrates, encodings, or quality levels.
*/

use limpiador_core::{
    types::{DuplicateGroup, Similarity},
    Error as CoreError, FileEntry, FileSize, Result as CoreResult,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tracing::{debug, info, warn};
use uuid::Uuid;

mod metadata_extractor;

use metadata_extractor::MetadataExtractor;

/// Audio file extensions supported
const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "flac", "wav", "ogg", "m4a", "aac", "wma", "opus", "ape", "wv", "tta",
];

/// Configuration for audio similarity detection
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioSimilarityConfig {
    /// Similarity threshold for metadata matching (0.0 = strict, 1.0 = loose)
    pub metadata_threshold: f64,
    /// Match by title and artist
    pub match_by_metadata: bool,
    /// Match by audio fingerprint (requires chromaprint feature)
    pub match_by_fingerprint: bool,
    /// Minimum duration difference (seconds) to consider different
    pub min_duration_diff: f64,
}

impl Default for AudioSimilarityConfig {
    fn default() -> Self {
        Self {
            metadata_threshold: 0.20, // 20% difference allowed in metadata
            match_by_metadata: true,
            match_by_fingerprint: false, // Disabled by default (requires ffmpeg)
            min_duration_diff: 2.0,      // 2 seconds tolerance
        }
    }
}

/// Represents an audio file with its metadata
#[derive(Debug, Clone)]
pub struct AudioFingerprint {
    pub path: PathBuf,
    pub file_entry: FileEntry,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_seconds: f64,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub codec: String,
}

/// Audio similarity finder
pub struct AudioSimilarityFinder {
    config: AudioSimilarityConfig,
    metadata_extractor: Arc<MetadataExtractor>,
}

impl AudioSimilarityFinder {
    /// Create a new audio similarity finder
    pub fn new(config: AudioSimilarityConfig) -> Self {
        Self {
            metadata_extractor: Arc::new(MetadataExtractor::new()),
            config,
        }
    }

    /// Check if file is a supported audio format
    pub fn is_audio_file(path: &Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| AUDIO_EXTENSIONS.contains(&ext.to_lowercase().as_str()))
            .unwrap_or(false)
    }

    /// Extract fingerprint from an audio file
    pub async fn fingerprint_audio(&self, file: &FileEntry) -> CoreResult<AudioFingerprint> {
        let path = file.path.as_path();

        debug!("Extracting metadata from audio: {}", path.display());

        // Extract audio metadata
        let metadata = self
            .metadata_extractor
            .extract_metadata(path)
            .await
            .map_err(|e| CoreError::Other(format!("Failed to extract audio metadata: {}", e)))?;

        Ok(AudioFingerprint {
            path: file.path.as_path().to_path_buf(),
            file_entry: file.clone(),
            title: metadata.title,
            artist: metadata.artist,
            album: metadata.album,
            duration_seconds: metadata.duration_seconds,
            bitrate: metadata.bitrate,
            sample_rate: metadata.sample_rate,
            codec: metadata.codec,
        })
    }

    /// Compare two audio fingerprints and return similarity score (0.0 = identical, 1.0 = different)
    pub fn compare_fingerprints(&self, fp1: &AudioFingerprint, fp2: &AudioFingerprint) -> f64 {
        // Duration check (must be similar)
        let duration_diff = (fp1.duration_seconds - fp2.duration_seconds).abs();
        if duration_diff > self.config.min_duration_diff {
            return 1.0; // Too different in duration
        }

        if !self.config.match_by_metadata {
            // If metadata matching is disabled, only compare by duration
            return duration_diff / fp1.duration_seconds.max(1.0);
        }

        // Compare metadata (title + artist)
        let mut similarity_score = 0.0;
        let mut factors = 0;

        // Compare titles
        if let (Some(title1), Some(title2)) = (&fp1.title, &fp2.title) {
            similarity_score += 1.0 - normalized_levenshtein(title1, title2);
            factors += 1;
        }

        // Compare artists
        if let (Some(artist1), Some(artist2)) = (&fp1.artist, &fp2.artist) {
            similarity_score += 1.0 - normalized_levenshtein(artist1, artist2);
            factors += 1;
        }

        // Compare albums (optional, lower weight)
        if let (Some(album1), Some(album2)) = (&fp1.album, &fp2.album) {
            let album_diff = 1.0 - normalized_levenshtein(album1, album2);
            similarity_score += album_diff * 0.5; // Lower weight for album
            factors += 1;
        }

        if factors == 0 {
            // No metadata to compare, use duration only
            return duration_diff / fp1.duration_seconds.max(1.0);
        }

        // Average similarity
        similarity_score / factors as f64
    }

    /// Find duplicate and similar audio files
    pub async fn find_similar_audio(
        &self,
        files: Vec<FileEntry>,
    ) -> CoreResult<Vec<DuplicateGroup>> {
        info!("Scanning {} files for audio", files.len());

        // Filter audio files
        let audio_files: Vec<FileEntry> = files
            .into_iter()
            .filter(|f| Self::is_audio_file(f.path.as_path()))
            .collect();

        info!("Found {} audio files", audio_files.len());

        if audio_files.is_empty() {
            return Ok(Vec::new());
        }

        // Extract fingerprints for all audio files
        let mut fingerprints: Vec<AudioFingerprint> = Vec::new();
        for file in audio_files {
            match self.fingerprint_audio(&file).await {
                Ok(fp) => fingerprints.push(fp),
                Err(e) => {
                    warn!(
                        "Failed to fingerprint {}: {}",
                        file.path.as_path().display(),
                        e
                    );
                }
            }
        }

        info!(
            "Successfully fingerprinted {} audio files",
            fingerprints.len()
        );

        // Group similar audio files
        let groups = self.group_similar_audio(fingerprints)?;

        Ok(groups)
    }

    /// Group similar audio files into duplicate groups
    fn group_similar_audio(
        &self,
        fingerprints: Vec<AudioFingerprint>,
    ) -> CoreResult<Vec<DuplicateGroup>> {
        let mut groups: Vec<DuplicateGroup> = Vec::new();
        let mut processed: Vec<bool> = vec![false; fingerprints.len()];

        for i in 0..fingerprints.len() {
            if processed[i] {
                continue;
            }

            let mut group_files = vec![fingerprints[i].file_entry.clone()];
            processed[i] = true;

            // Find all audio files similar to this one
            for j in (i + 1)..fingerprints.len() {
                if processed[j] {
                    continue;
                }

                let similarity = self.compare_fingerprints(&fingerprints[i], &fingerprints[j]);

                if similarity <= self.config.metadata_threshold {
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

                // Sort by bitrate/quality descending (keep highest quality)
                group_files.sort_by(|a, b| b.metadata.size.0.cmp(&a.metadata.size.0));

                groups.push(DuplicateGroup {
                    id: Uuid::new_v4(),
                    files: group_files,
                    total_size: FileSize(total_size),
                    potential_savings: FileSize(total_size - largest_size),
                    similarity: Similarity::from_percentage(
                        ((1.0 - self.config.metadata_threshold) * 100.0) as f32,
                    ),
                });
            }
        }

        // Sort groups by potential savings descending
        groups.sort_by(|a, b| b.potential_savings.0.cmp(&a.potential_savings.0));

        Ok(groups)
    }
}

/// Calculate normalized Levenshtein distance (0.0 = identical, 1.0 = completely different)
fn normalized_levenshtein(s1: &str, s2: &str) -> f64 {
    let s1_lower = s1.to_lowercase();
    let s2_lower = s2.to_lowercase();

    let len1 = s1_lower.chars().count();
    let len2 = s2_lower.chars().count();

    if len1 == 0 && len2 == 0 {
        return 0.0;
    }

    let distance = levenshtein_distance(&s1_lower, &s2_lower);
    let max_len = len1.max(len2) as f64;

    distance as f64 / max_len
}

/// Calculate Levenshtein distance between two strings
fn levenshtein_distance(s1: &str, s2: &str) -> usize {
    let s1_chars: Vec<char> = s1.chars().collect();
    let s2_chars: Vec<char> = s2.chars().collect();
    let len1 = s1_chars.len();
    let len2 = s2_chars.len();

    let mut matrix = vec![vec![0; len2 + 1]; len1 + 1];

    for i in 0..=len1 {
        matrix[i][0] = i;
    }
    for j in 0..=len2 {
        matrix[0][j] = j;
    }

    for i in 1..=len1 {
        for j in 1..=len2 {
            let cost = if s1_chars[i - 1] == s2_chars[j - 1] {
                0
            } else {
                1
            };
            matrix[i][j] = (matrix[i - 1][j] + 1)
                .min(matrix[i][j - 1] + 1)
                .min(matrix[i - 1][j - 1] + cost);
        }
    }

    matrix[len1][len2]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_levenshtein_distance() {
        assert_eq!(levenshtein_distance("hello", "hello"), 0);
        assert_eq!(levenshtein_distance("hello", "hallo"), 1);
        assert_eq!(levenshtein_distance("hello", "world"), 4);
    }

    #[test]
    fn test_normalized_levenshtein() {
        assert_eq!(normalized_levenshtein("hello", "hello"), 0.0);
        assert!(normalized_levenshtein("hello", "hallo") > 0.0);
        assert!(normalized_levenshtein("hello", "hallo") < 0.5);
    }

    #[test]
    fn test_is_audio_file() {
        assert!(AudioSimilarityFinder::is_audio_file(Path::new("song.mp3")));
        assert!(AudioSimilarityFinder::is_audio_file(Path::new(
            "music.flac"
        )));
        assert!(!AudioSimilarityFinder::is_audio_file(Path::new(
            "video.mp4"
        )));
        assert!(!AudioSimilarityFinder::is_audio_file(Path::new(
            "image.jpg"
        )));
    }
}
