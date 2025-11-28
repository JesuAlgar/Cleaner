use anyhow::{Context, Result};
use audiotags::Tag;
use std::fs::File;
use std::path::Path;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use tracing::{debug, warn};

/// Audio metadata extracted from a file
#[derive(Debug, Clone)]
pub struct AudioMetadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_seconds: f64,
    pub bitrate: u32,
    pub sample_rate: u32,
    pub codec: String,
}

/// Extracts metadata from audio files
pub struct MetadataExtractor;

impl MetadataExtractor {
    pub fn new() -> Self {
        Self
    }

    /// Extract metadata from an audio file
    pub async fn extract_metadata(&self, path: &Path) -> Result<AudioMetadata> {
        debug!("Extracting metadata from: {}", path.display());

        // Extract technical metadata using Symphonia
        let (duration_seconds, sample_rate, codec) = self.extract_technical_metadata(path)?;

        // Extract tags (title, artist, album) using audiotags
        let (title, artist, album) = self.extract_tags(path)?;

        // Estimate bitrate from file size and duration
        let bitrate = self.estimate_bitrate(path, duration_seconds)?;

        Ok(AudioMetadata {
            title,
            artist,
            album,
            duration_seconds,
            bitrate,
            sample_rate,
            codec,
        })
    }

    /// Extract technical metadata using Symphonia
    fn extract_technical_metadata(&self, path: &Path) -> Result<(f64, u32, String)> {
        let file = File::open(path).context("Failed to open audio file")?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());

        // Create a hint to help the format registry guess the format
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(extension);
        }

        // Probe the media source
        let format_opts = FormatOptions::default();
        let metadata_opts = MetadataOptions::default();

        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &format_opts, &metadata_opts)
            .context("Failed to probe audio format")?;

        let mut format = probed.format;

        // Find the first audio track
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != symphonia::core::codecs::CODEC_TYPE_NULL)
            .context("No audio tracks found")?;

        let codec_params = &track.codec_params;

        // Extract sample rate
        let sample_rate = codec_params
            .sample_rate
            .context("Sample rate not available")? as u32;

        // Extract codec name
        let codec = format!("{:?}", codec_params.codec);

        // Calculate duration
        let duration_seconds = if let Some(n_frames) = codec_params.n_frames {
            // Duration from frame count
            n_frames as f64 / sample_rate as f64
        } else if let Some(time_base) = codec_params.time_base {
            // Duration from time base and track length
            if let Some(duration) = format.metadata().current().and_then(|m| {
                m.tags().iter().find_map(|tag| {
                    if tag.key == "DURATION" {
                        tag.value.to_string().parse::<f64>().ok()
                    } else {
                        None
                    }
                })
            }) {
                duration
            } else {
                // Try to read entire file to calculate duration
                let mut total_frames = 0u64;
                while let Ok(_packet) = format.next_packet() {
                    total_frames += 1;
                }
                total_frames as f64 * time_base.numer as f64
                    / (time_base.denom as f64 * sample_rate as f64)
            }
        } else {
            // Fallback: estimate from file size (very rough)
            warn!("Could not determine exact duration for {}", path.display());
            1.0 // Default to 1 second if unknown
        };

        Ok((duration_seconds, sample_rate, codec))
    }

    /// Extract tags (title, artist, album) using audiotags
    fn extract_tags(
        &self,
        path: &Path,
    ) -> Result<(Option<String>, Option<String>, Option<String>)> {
        // audiotags solo soporta ciertos contenedores (mp3/flac/m4a/etc.). Para OGG/WAV sin tags,
        // devolvemos None sin warning ruidoso.
        match Tag::new().read_from_path(path) {
            Ok(tag) => {
                let title = tag.title().map(|s| s.to_string());
                let artist = tag.artist().map(|s| s.to_string());
                let album = tag.album_title().map(|s| s.to_string());

                debug!(
                    "Extracted tags - Title: {:?}, Artist: {:?}, Album: {:?}",
                    title, artist, album
                );

                Ok((title, artist, album))
            }
            Err(e) => {
                // Silenciar formatos sin tags (ogg/wav, etc.) a nivel debug
                debug!("No tags for {}: {}", path.display(), e);
                Ok((None, None, None))
            }
        }
    }

    /// Estimate bitrate from file size and duration
    fn estimate_bitrate(&self, path: &Path, duration_seconds: f64) -> Result<u32> {
        if duration_seconds <= 0.0 {
            return Ok(0);
        }

        let metadata = std::fs::metadata(path).context("Failed to read file metadata")?;
        let file_size_bytes = metadata.len();

        // Bitrate (kbps) = (file_size_bytes * 8) / (duration_seconds * 1000)
        let bitrate_kbps = (file_size_bytes as f64 * 8.0) / (duration_seconds * 1000.0);

        Ok(bitrate_kbps as u32)
    }
}

impl Default for MetadataExtractor {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_bitrate_estimation() {
        let extractor = MetadataExtractor::new();

        // 1 MB file, 100 seconds duration
        // Expected: (1_000_000 * 8) / (100 * 1000) = 80 kbps
        // We can't test this directly without mocking file I/O
        // So we'll just ensure the struct can be created
        assert!(extractor
            .estimate_bitrate(Path::new("nonexistent.mp3"), 100.0)
            .is_err());
    }
}
