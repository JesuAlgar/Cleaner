/*!
# Example: Video Similarity Detection

Este ejemplo demuestra cómo usar el detector de similitud de videos
para encontrar duplicados y videos similares.

## Requisitos

- FFmpeg instalado en el sistema
- Videos de prueba en un directorio

## Instalación de FFmpeg

### Windows
```bash
choco install ffmpeg
# O descargar desde https://ffmpeg.org/download.html
```

### macOS
```bash
brew install ffmpeg
```

### Linux (Ubuntu/Debian)
```bash
sudo apt-get install ffmpeg libavcodec-dev libavformat-dev libavutil-dev libswscale-dev
```
*/

use chrono::Utc;
use limpiador_core::{FileEntry, FileMetadata, FileSize, FileTime};
use limpiador_similar::video::{VideoMetadata, VideoSimilarityFinder};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    println!("=== Limpiador Video Similarity - Example ===\n");

    // 1. Inicializar FFmpeg
    println!("🎬 Initializing FFmpeg...");
    VideoSimilarityFinder::init()?;
    println!("✅ FFmpeg initialized\n");

    // 2. Crear detector
    let mut finder = VideoSimilarityFinder::new()
        .with_threshold(0.85)
        .with_keyframes(10);

    println!("📊 Configuration:");
    println!("  Threshold: 0.85");
    println!("  Keyframes: 10\n");

    // 3. Ejemplo 1: Extraer metadatos de un video
    println!("=== Example 1: Extract Video Metadata ===\n");

    // Nota: Reemplaza con la ruta a un video real
    let test_video = PathBuf::from("test_video.mp4");

    if test_video.exists() {
        println!("📹 Extracting metadata from: {}", test_video.display());

        match finder.extract_metadata(&test_video) {
            Ok(metadata) => {
                println!("\n✅ Metadata extracted:");
                print_metadata(&metadata);
            }
            Err(e) => {
                println!("❌ Failed to extract metadata: {}", e);
                println!("   Make sure the file is a valid video");
            }
        }
    } else {
        println!("⚠️  Test video not found: {}", test_video.display());
        println!("   Creating example with simulated data...\n");

        // Simular metadatos
        let example_metadata = VideoMetadata {
            duration_secs: 120.5,
            width: 1920,
            height: 1080,
            video_codec: "h264".to_string(),
            audio_codec: Some("aac".to_string()),
            bitrate: 5000000,
            fps: 30.0,
            total_frames: 3615,
            has_audio: true,
        };

        println!("📊 Example metadata:");
        print_metadata(&example_metadata);
    }

    println!("\n{}\n", "=".repeat(60));

    // 4. Ejemplo 2: Comparar similitud de metadatos
    println!("=== Example 2: Compare Video Metadata ===\n");

    let video1 = VideoMetadata {
        duration_secs: 120.0,
        width: 1920,
        height: 1080,
        video_codec: "h264".to_string(),
        audio_codec: Some("aac".to_string()),
        bitrate: 5000000,
        fps: 30.0,
        total_frames: 3600,
        has_audio: true,
    };

    let video2_same = VideoMetadata {
        duration_secs: 120.0,
        width: 1920,
        height: 1080,
        video_codec: "h264".to_string(),
        audio_codec: Some("aac".to_string()),
        bitrate: 4800000, // Slightly different bitrate
        fps: 30.0,
        total_frames: 3600,
        has_audio: true,
    };

    let video3_different_res = VideoMetadata {
        duration_secs: 120.0,
        width: 1280,
        height: 720,
        video_codec: "h264".to_string(),
        audio_codec: Some("aac".to_string()),
        bitrate: 3000000,
        fps: 30.0,
        total_frames: 3600,
        has_audio: true,
    };

    let video4_different = VideoMetadata {
        duration_secs: 60.0,
        width: 640,
        height: 480,
        video_codec: "h265".to_string(),
        audio_codec: None,
        bitrate: 1000000,
        fps: 24.0,
        total_frames: 1440,
        has_audio: false,
    };

    println!("Comparing videos:");
    println!("  Video 1: 1920x1080, 120s, h264, 30fps");
    println!("  Video 2: 1920x1080, 120s, h264, 30fps (same)");
    println!("  Video 3: 1280x720,  120s, h264, 30fps (lower res)");
    println!("  Video 4: 640x480,   60s,  h265, 24fps (different)\n");

    let sim_same = video1.similarity(&video2_same);
    let sim_lower_res = video1.similarity(&video3_different_res);
    let sim_different = video1.similarity(&video4_different);

    println!("Similarity scores:");
    println!(
        "  Video 1 vs Video 2 (same):       {:.2}% {}",
        sim_same * 100.0,
        get_emoji(sim_same)
    );
    println!(
        "  Video 1 vs Video 3 (lower res):  {:.2}% {}",
        sim_lower_res * 100.0,
        get_emoji(sim_lower_res)
    );
    println!(
        "  Video 1 vs Video 4 (different):  {:.2}% {}",
        sim_different * 100.0,
        get_emoji(sim_different)
    );

    println!("\n{}\n", "=".repeat(60));

    // 5. Ejemplo 3: Buscar videos similares en un directorio
    println!("=== Example 3: Find Similar Videos ===\n");

    // Directorio de prueba (ajusta según tu sistema)
    let test_dirs = vec![
        PathBuf::from("./test_videos"),
        PathBuf::from("./videos"),
        PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Videos"),
    ];

    let mut video_dir = None;
    for dir in test_dirs {
        if dir.exists() && dir.is_dir() {
            video_dir = Some(dir);
            break;
        }
    }

    if let Some(dir) = video_dir {
        println!("📁 Scanning directory: {}", dir.display());

        // Simular lista de archivos (en un caso real, usarías el scanner)
        let test_files = vec![
            create_test_file_entry(&dir.join("video1.mp4"), 100),
            create_test_file_entry(&dir.join("video2.mp4"), 95),
            create_test_file_entry(&dir.join("video3.mkv"), 200),
        ];

        println!("  Found {} video files\n", test_files.len());

        println!("🔍 Analyzing videos...");
        println!("  This may take a while depending on video size and count\n");

        match finder.find_similar(&test_files).await {
            Ok(groups) => {
                if groups.is_empty() {
                    println!("✅ No similar videos found");
                } else {
                    println!("✅ Found {} groups of similar videos:\n", groups.len());

                    for (i, group) in groups.iter().enumerate() {
                        println!("Group {}:", i + 1);
                        println!("  Similarity: {:.2}%", group.similarity_score * 100.0);
                        println!("  Total size: {}", format_bytes(group.total_size));
                        println!("  Videos:");
                        for video in &group.videos {
                            println!("    - {}", video.display());
                        }
                        println!();
                    }
                }
            }
            Err(e) => {
                println!("❌ Failed to analyze videos: {}", e);
                println!("   Make sure FFmpeg is properly installed");
            }
        }
    } else {
        println!("⚠️  No video directory found");
        println!("   Place some videos in ./test_videos/ to try this example");
    }

    println!("\n{}\n", "=".repeat(60));

    // 6. Ejemplo 4: Casos de uso
    println!("=== Example 4: Use Cases ===\n");

    println!("📌 Common use cases for video similarity detection:\n");

    println!("1. Find duplicate videos with different names");
    println!("   - Same video downloaded multiple times");
    println!("   - Videos renamed but identical content\n");

    println!("2. Find re-encoded versions");
    println!("   - Same video in different qualities (1080p vs 720p)");
    println!("   - Different codecs (h264 vs h265)\n");

    println!("3. Find similar clips");
    println!("   - Different cuts of the same source");
    println!("   - Trailers vs full movies\n");

    println!("4. Organize video library");
    println!("   - Remove duplicates to save space");
    println!("   - Keep only best quality versions\n");

    println!("=== Example completed successfully! ===");

    Ok(())
}

fn print_metadata(metadata: &VideoMetadata) {
    println!(
        "  Duration:     {:.2}s ({} frames)",
        metadata.duration_secs, metadata.total_frames
    );
    println!("  Resolution:   {}x{}", metadata.width, metadata.height);
    println!("  Video codec:  {}", metadata.video_codec);
    println!(
        "  Audio codec:  {}",
        metadata.audio_codec.as_deref().unwrap_or("none")
    );
    println!("  Bitrate:      {}", format_bitrate(metadata.bitrate));
    println!("  FPS:          {:.2}", metadata.fps);
    println!(
        "  Has audio:    {}",
        if metadata.has_audio { "yes" } else { "no" }
    );
}

fn get_emoji(similarity: f64) -> &'static str {
    if similarity >= 0.95 {
        "✅ (very similar)"
    } else if similarity >= 0.85 {
        "🟢 (similar)"
    } else if similarity >= 0.70 {
        "🟡 (somewhat similar)"
    } else if similarity >= 0.50 {
        "🟠 (slightly similar)"
    } else {
        "🔴 (different)"
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * 1024;
    const GB: u64 = MB * 1024;

    if bytes >= GB {
        format!("{:.2} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.2} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.2} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

fn format_bitrate(bitrate: i64) -> String {
    const KBPS: i64 = 1000;
    const MBPS: i64 = KBPS * 1000;

    if bitrate >= MBPS {
        format!("{:.2} Mbps", bitrate as f64 / MBPS as f64)
    } else if bitrate >= KBPS {
        format!("{:.0} kbps", bitrate as f64 / KBPS as f64)
    } else {
        format!("{} bps", bitrate)
    }
}

fn create_test_file_entry(path: &PathBuf, size_mb: u64) -> FileEntry {
    FileEntry {
        path: path.clone(),
        metadata: FileMetadata {
            size: FileSize(size_mb * 1024 * 1024),
            modified: FileTime(Utc::now()),
            accessed: FileTime(Utc::now()),
            created: FileTime(Utc::now()),
        },
    }
}
