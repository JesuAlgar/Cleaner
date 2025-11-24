/*!
# Frame Extractor

Extracts frames from video files using FFmpeg.
*/

use anyhow::{Context, Result};
use image::{DynamicImage, ImageBuffer, Rgb};
use std::path::Path;
use std::process::{Command, Stdio};
use tracing::{debug, warn};

/// Video metadata
#[derive(Debug, Clone)]
pub struct VideoMetadata {
    pub duration_seconds: f64,
    pub width: u32,
    pub height: u32,
    pub codec: String,
    pub bitrate: u64,
}

/// Frame extractor using FFmpeg
pub struct FrameExtractor {
    ffmpeg_path: String,
    ffprobe_path: String,
}

impl FrameExtractor {
    /// Create a new frame extractor
    pub fn new() -> Self {
        Self {
            ffmpeg_path: "ffmpeg".to_string(),
            ffprobe_path: "ffprobe".to_string(),
        }
    }

    /// Get video metadata using ffprobe
    pub async fn get_video_metadata(&self, video_path: &Path) -> Result<VideoMetadata> {
        let output = Command::new(&self.ffprobe_path)
            .args(&[
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height,codec_name,bit_rate,duration",
                "-of",
                "default=noprint_wrappers=1",
                video_path.to_str().context("Invalid path")?,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .context("Failed to run ffprobe")?;

        let stdout = String::from_utf8_lossy(&output.stdout);

        // Parse output
        let mut width = 0;
        let mut height = 0;
        let mut codec = String::from("unknown");
        let mut bitrate = 0;
        let mut duration = 0.0;

        for line in stdout.lines() {
            if let Some((key, value)) = line.split_once('=') {
                match key {
                    "width" => width = value.parse().unwrap_or(0),
                    "height" => height = value.parse().unwrap_or(0),
                    "codec_name" => codec = value.to_string(),
                    "bit_rate" => bitrate = value.parse().unwrap_or(0),
                    "duration" => duration = value.parse().unwrap_or(0.0),
                    _ => {}
                }
            }
        }

        // Fallback: try to get duration from container if not in stream
        if duration == 0.0 {
            duration = self
                .get_container_duration(video_path)
                .await
                .unwrap_or(60.0);
        }

        Ok(VideoMetadata {
            duration_seconds: duration,
            width,
            height,
            codec,
            bitrate,
        })
    }

    /// Get duration from container metadata
    async fn get_container_duration(&self, video_path: &Path) -> Result<f64> {
        let output = Command::new(&self.ffprobe_path)
            .args(&[
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "default=noprint_wrappers=1:nokey=1",
                video_path.to_str().context("Invalid path")?,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .context("Failed to run ffprobe")?;

        let stdout = String::from_utf8_lossy(&output.stdout);
        let duration: f64 = stdout.trim().parse().unwrap_or(60.0);

        Ok(duration)
    }

    /// Extract frames at specific timestamps
    pub async fn extract_frames(
        &self,
        video_path: &Path,
        timestamps: &[f64],
    ) -> Result<Vec<DynamicImage>> {
        let mut frames = Vec::new();

        for &timestamp in timestamps {
            match self.extract_single_frame(video_path, timestamp).await {
                Ok(frame) => frames.push(frame),
                Err(e) => {
                    warn!(
                        "Failed to extract frame at {}s from {}: {}",
                        timestamp,
                        video_path.display(),
                        e
                    );
                }
            }
        }

        Ok(frames)
    }

    /// Extract a single frame at a specific timestamp
    async fn extract_single_frame(
        &self,
        video_path: &Path,
        timestamp: f64,
    ) -> Result<DynamicImage> {
        debug!("Extracting frame at {}s", timestamp);

        // Use ffmpeg to extract frame as PNG to stdout
        let output = Command::new(&self.ffmpeg_path)
            .args(&[
                "-ss",
                &timestamp.to_string(),
                "-i",
                video_path.to_str().context("Invalid path")?,
                "-vframes",
                "1",
                "-f",
                "image2pipe",
                "-vcodec",
                "png",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .context("Failed to run ffmpeg")?;

        if !output.status.success() {
            anyhow::bail!("FFmpeg failed with status: {}", output.status);
        }

        // Load image from bytes
        let img = image::load_from_memory_with_format(&output.stdout, image::ImageFormat::Png)
            .context("Failed to load frame")?;

        Ok(img)
    }
}

impl Default for FrameExtractor {
    fn default() -> Self {
        Self::new()
    }
}
