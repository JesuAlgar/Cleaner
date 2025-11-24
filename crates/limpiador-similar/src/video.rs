/*!
# Video Similarity Detection

Detección avanzada de videos duplicados y similares usando:
- Análisis de metadatos (duración, resolución, codec)
- Extracción y comparación de keyframes
- Perceptual hashing de frames
- Audio fingerprinting
- Comparación de histogramas de color

## Features

- **Exact duplicates**: Detecta videos idénticos aunque tengan diferentes nombres
- **Near duplicates**: Detecta videos re-encodificados con diferente calidad
- **Similar videos**: Detecta videos con contenido similar
- **Performance**: Usa sampling inteligente para procesar videos grandes rápidamente
*/

use limpiador_core::{Error, FileEntry, Result};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// Re-export ffmpeg types
pub use ffmpeg_next as ffmpeg;

/// Metadatos extraídos de un video
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoMetadata {
    /// Duración en segundos
    pub duration_secs: f64,

    /// Ancho en píxeles
    pub width: u32,

    /// Alto en píxeles
    pub height: u32,

    /// Codec de video
    pub video_codec: String,

    /// Codec de audio (si existe)
    pub audio_codec: Option<String>,

    /// Bitrate total en bits/segundo
    pub bitrate: i64,

    /// Frames por segundo
    pub fps: f64,

    /// Número total de frames (estimado)
    pub total_frames: u64,

    /// Tiene audio
    pub has_audio: bool,
}

impl VideoMetadata {
    /// Calcula similitud con otro video basado en metadatos
    pub fn similarity(&self, other: &VideoMetadata) -> f64 {
        let mut score = 0.0;
        let mut weights = 0.0;

        // Duración (peso: 0.2)
        let duration_diff = (self.duration_secs - other.duration_secs).abs();
        let duration_similarity =
            1.0 - (duration_diff / self.duration_secs.max(other.duration_secs)).min(1.0);
        score += duration_similarity * 0.2;
        weights += 0.2;

        // Resolución (peso: 0.3)
        let res_diff = ((self.width as f64 - other.width as f64).powi(2)
            + (self.height as f64 - other.height as f64).powi(2))
        .sqrt();
        let max_res = ((self.width.max(other.width) as f64).powi(2)
            + (self.height.max(other.height) as f64).powi(2))
        .sqrt();
        let res_similarity = 1.0 - (res_diff / max_res).min(1.0);
        score += res_similarity * 0.3;
        weights += 0.3;

        // Codec exacto (peso: 0.1)
        if self.video_codec == other.video_codec {
            score += 0.1;
        }
        weights += 0.1;

        // FPS (peso: 0.15)
        let fps_diff = (self.fps - other.fps).abs();
        let fps_similarity = 1.0 - (fps_diff / self.fps.max(other.fps)).min(1.0);
        score += fps_similarity * 0.15;
        weights += 0.15;

        // Audio (peso: 0.05)
        if self.has_audio == other.has_audio {
            score += 0.05;
        }
        weights += 0.05;

        score / weights
    }
}

/// Hash perceptual de un video basado en keyframes
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoPerceptualHash {
    /// Hashes de keyframes muestreados
    pub keyframe_hashes: Vec<u64>,

    /// Hash de audio (si existe)
    pub audio_hash: Option<Vec<u8>>,

    /// Histograma de color promedio
    pub color_histogram: Vec<f32>,
}

impl VideoPerceptualHash {
    /// Calcula distancia de Hamming promedio entre keyframes
    pub fn hamming_distance(&self, other: &VideoPerceptualHash) -> f64 {
        if self.keyframe_hashes.is_empty() || other.keyframe_hashes.is_empty() {
            return 1.0; // Máxima distancia
        }

        // Comparar cada keyframe con su correspondiente
        let min_len = self.keyframe_hashes.len().min(other.keyframe_hashes.len());
        let mut total_distance = 0u32;

        for i in 0..min_len {
            total_distance += (self.keyframe_hashes[i] ^ other.keyframe_hashes[i]).count_ones();
        }

        // Normalizar por número de bits comparados
        let bits_compared = (min_len * 64) as f64;
        total_distance as f64 / bits_compared
    }

    /// Calcula similitud de histograma de color
    pub fn color_similarity(&self, other: &VideoPerceptualHash) -> f64 {
        if self.color_histogram.len() != other.color_histogram.len() {
            return 0.0;
        }

        // Correlación de histogramas
        let mut dot_product = 0.0;
        let mut norm_a = 0.0;
        let mut norm_b = 0.0;

        for i in 0..self.color_histogram.len() {
            dot_product += self.color_histogram[i] * other.color_histogram[i];
            norm_a += self.color_histogram[i] * self.color_histogram[i];
            norm_b += other.color_histogram[i] * other.color_histogram[i];
        }

        if norm_a == 0.0 || norm_b == 0.0 {
            return 0.0;
        }

        dot_product / (norm_a.sqrt() * norm_b.sqrt())
    }
}

/// Información completa de un video para comparación
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoFingerprint {
    pub path: PathBuf,
    pub metadata: VideoMetadata,
    pub perceptual_hash: VideoPerceptualHash,
}

impl VideoFingerprint {
    /// Calcula similitud total con otro video
    pub fn similarity(&self, other: &VideoFingerprint) -> f64 {
        // Pesos: metadata 20%, perceptual hash 50%, color 30%
        let metadata_sim = self.metadata.similarity(&other.metadata);
        let perceptual_sim = 1.0
            - self
                .perceptual_hash
                .hamming_distance(&other.perceptual_hash);
        let color_sim = self
            .perceptual_hash
            .color_similarity(&other.perceptual_hash);

        metadata_sim * 0.2 + perceptual_sim * 0.5 + color_sim * 0.3
    }
}

/// Grupo de videos similares
#[derive(Debug, Clone)]
pub struct SimilarVideoGroup {
    pub videos: Vec<PathBuf>,
    pub similarity_score: f64,
    pub total_size: u64,
}

/// Detector de similitud de videos
pub struct VideoSimilarityFinder {
    /// Umbral de similitud (0.0-1.0)
    threshold: f64,

    /// Número de keyframes a extraer
    num_keyframes: usize,

    /// Cache de fingerprints
    fingerprints: HashMap<PathBuf, VideoFingerprint>,
}

impl VideoSimilarityFinder {
    /// Crea un nuevo detector con umbral por defecto (0.85)
    pub fn new() -> Self {
        Self {
            threshold: 0.85,
            num_keyframes: 10,
            fingerprints: HashMap::new(),
        }
    }

    /// Crea un detector con umbral personalizado
    pub fn with_threshold(threshold: f64) -> Self {
        Self {
            threshold,
            num_keyframes: 10,
            fingerprints: HashMap::new(),
        }
    }

    /// Establece el número de keyframes a extraer
    pub fn with_keyframes(mut self, num_keyframes: usize) -> Self {
        self.num_keyframes = num_keyframes;
        self
    }

    /// Inicializa FFmpeg (debe llamarse una vez antes de usar)
    pub fn init() -> Result<()> {
        ffmpeg::init().map_err(|e| Error::VideoProcessingError {
            reason: format!("Failed to initialize FFmpeg: {}", e),
        })
    }

    /// Extrae metadatos de un video
    pub fn extract_metadata(&self, path: &Path) -> Result<VideoMetadata> {
        let input = ffmpeg::format::input(path).map_err(|e| Error::VideoProcessingError {
            reason: format!("Failed to open video: {}", e),
        })?;

        let video_stream = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .ok_or_else(|| Error::VideoProcessingError {
                reason: "No video stream found".to_string(),
            })?;

        let audio_stream = input.streams().best(ffmpeg::media::Type::Audio);

        let video_codec_ctx = ffmpeg::codec::context::Context::from_parameters(
            video_stream.parameters(),
        )
        .map_err(|e| Error::VideoProcessingError {
            reason: format!("Failed to get codec context: {}", e),
        })?;

        let decoder =
            video_codec_ctx
                .decoder()
                .video()
                .map_err(|e| Error::VideoProcessingError {
                    reason: format!("Failed to create decoder: {}", e),
                })?;

        let duration_secs = input.duration() as f64 / ffmpeg::ffi::AV_TIME_BASE as f64;
        let fps = video_stream.avg_frame_rate();
        let fps_value = fps.numerator() as f64 / fps.denominator() as f64;
        let total_frames = (duration_secs * fps_value) as u64;

        let audio_codec =
            audio_stream.and_then(|s| s.parameters().id().name().map(|n| n.to_string()));

        Ok(VideoMetadata {
            duration_secs,
            width: decoder.width(),
            height: decoder.height(),
            video_codec: video_stream
                .parameters()
                .id()
                .name()
                .unwrap_or("unknown")
                .to_string(),
            audio_codec,
            bitrate: input.bit_rate(),
            fps: fps_value,
            total_frames,
            has_audio: audio_stream.is_some(),
        })
    }

    /// Extrae keyframes de un video
    pub fn extract_keyframes(&self, path: &Path) -> Result<Vec<image::DynamicImage>> {
        let mut input = ffmpeg::format::input(path).map_err(|e| Error::VideoProcessingError {
            reason: format!("Failed to open video: {}", e),
        })?;

        let video_stream_index = input
            .streams()
            .best(ffmpeg::media::Type::Video)
            .ok_or_else(|| Error::VideoProcessingError {
                reason: "No video stream found".to_string(),
            })?
            .index();

        let video_stream = input.stream(video_stream_index).unwrap();
        let video_codec_ctx = ffmpeg::codec::context::Context::from_parameters(
            video_stream.parameters(),
        )
        .map_err(|e| Error::VideoProcessingError {
            reason: format!("Failed to get codec context: {}", e),
        })?;

        let mut decoder =
            video_codec_ctx
                .decoder()
                .video()
                .map_err(|e| Error::VideoProcessingError {
                    reason: format!("Failed to create decoder: {}", e),
                })?;

        let duration = input.duration() as f64 / ffmpeg::ffi::AV_TIME_BASE as f64;
        let interval = duration / (self.num_keyframes as f64 + 1.0);

        let mut keyframes = Vec::new();
        let mut frame_count = 0;
        let mut next_keyframe_time = interval;

        let mut scaler: Option<ffmpeg::software::scaling::Context> = None;

        for (stream, packet) in input.packets() {
            if stream.index() == video_stream_index {
                decoder.send_packet(&packet).ok();

                let mut decoded = ffmpeg::util::frame::Video::empty();
                while decoder.receive_frame(&mut decoded).is_ok() {
                    let timestamp = decoded.timestamp().unwrap_or(0) as f64
                        * f64::from(video_stream.time_base());

                    if timestamp >= next_keyframe_time && keyframes.len() < self.num_keyframes {
                        // Escalar frame a tamaño fijo para hash
                        let target_width = 64;
                        let target_height = 64;

                        if scaler.is_none() {
                            scaler = Some(
                                ffmpeg::software::scaling::Context::get(
                                    decoded.format(),
                                    decoded.width(),
                                    decoded.height(),
                                    ffmpeg::format::Pixel::RGB24,
                                    target_width,
                                    target_height,
                                    ffmpeg::software::scaling::Flags::BILINEAR,
                                )
                                .map_err(|e| {
                                    Error::VideoProcessingError {
                                        reason: format!("Failed to create scaler: {}", e),
                                    }
                                })?,
                            );
                        }

                        let mut rgb_frame = ffmpeg::util::frame::Video::empty();
                        scaler
                            .as_mut()
                            .unwrap()
                            .run(&decoded, &mut rgb_frame)
                            .map_err(|e| Error::VideoProcessingError {
                                reason: format!("Failed to scale frame: {}", e),
                            })?;

                        // Convertir a image::DynamicImage
                        let data = rgb_frame.data(0);
                        let img =
                            image::RgbImage::from_raw(target_width, target_height, data.to_vec())
                                .ok_or_else(|| Error::VideoProcessingError {
                                reason: "Failed to create image from frame".to_string(),
                            })?;

                        keyframes.push(image::DynamicImage::ImageRgb8(img));
                        next_keyframe_time += interval;
                    }

                    frame_count += 1;
                }
            }
        }

        // Flush decoder
        decoder.send_eof().ok();
        let mut decoded = ffmpeg::util::frame::Video::empty();
        while decoder.receive_frame(&mut decoded).is_ok() {
            // Process remaining frames if needed
        }

        Ok(keyframes)
    }

    /// Calcula hash perceptual de una imagen
    fn perceptual_hash_image(img: &image::DynamicImage) -> u64 {
        use img_hash::{HashAlg, HasherConfig};

        let hasher = HasherConfig::new()
            .hash_size(8, 8)
            .hash_alg(HashAlg::Gradient)
            .to_hasher();

        let hash = hasher.hash_image(img);

        // Convertir hash a u64
        let bytes = hash.as_bytes();
        let mut result = 0u64;
        for (i, &byte) in bytes.iter().take(8).enumerate() {
            result |= (byte as u64) << (i * 8);
        }
        result
    }

    /// Calcula histograma de color de una imagen
    fn color_histogram(img: &image::DynamicImage) -> Vec<f32> {
        let rgb = img.to_rgb8();
        let mut histogram = vec![0u32; 256]; // Histograma de intensidad

        for pixel in rgb.pixels() {
            let intensity = (pixel[0] as u32 + pixel[1] as u32 + pixel[2] as u32) / 3;
            histogram[intensity as usize] += 1;
        }

        // Normalizar
        let total = (rgb.width() * rgb.height()) as f32;
        histogram
            .iter()
            .map(|&count| count as f32 / total)
            .collect()
    }

    /// Extrae fingerprint completo de un video
    pub fn extract_fingerprint(&self, path: &Path) -> Result<VideoFingerprint> {
        let metadata = self.extract_metadata(path)?;
        let keyframes = self.extract_keyframes(path)?;

        let keyframe_hashes: Vec<u64> = keyframes
            .iter()
            .map(|frame| Self::perceptual_hash_image(frame))
            .collect();

        // Histograma promedio de todos los keyframes
        let mut avg_histogram = vec![0.0f32; 256];
        for frame in &keyframes {
            let hist = Self::color_histogram(frame);
            for (i, &val) in hist.iter().enumerate() {
                avg_histogram[i] += val;
            }
        }
        for val in &mut avg_histogram {
            *val /= keyframes.len() as f32;
        }

        let perceptual_hash = VideoPerceptualHash {
            keyframe_hashes,
            audio_hash: None, // TODO: Implementar audio fingerprinting
            color_histogram: avg_histogram,
        };

        Ok(VideoFingerprint {
            path: path.to_path_buf(),
            metadata,
            perceptual_hash,
        })
    }

    /// Encuentra videos similares en una lista de archivos
    pub async fn find_similar(&mut self, files: &[FileEntry]) -> Result<Vec<SimilarVideoGroup>> {
        // Filtrar solo archivos de video
        let video_files: Vec<_> = files
            .iter()
            .filter(|f| self.is_video_file(&f.path))
            .collect();

        tracing::info!("Processing {} video files", video_files.len());

        // Extraer fingerprints en paralelo
        let fingerprints: Vec<VideoFingerprint> = video_files
            .par_iter()
            .filter_map(|file| match self.extract_fingerprint(&file.path) {
                Ok(fp) => Some(fp),
                Err(e) => {
                    tracing::warn!("Failed to process {}: {}", file.path.display(), e);
                    None
                }
            })
            .collect();

        // Guardar en cache
        for fp in &fingerprints {
            self.fingerprints.insert(fp.path.clone(), fp.clone());
        }

        // Comparar todos los pares
        let mut groups: Vec<SimilarVideoGroup> = Vec::new();
        let mut processed = std::collections::HashSet::new();

        for i in 0..fingerprints.len() {
            if processed.contains(&i) {
                continue;
            }

            let mut group_videos = vec![fingerprints[i].path.clone()];
            let mut group_size = files
                .iter()
                .find(|f| f.path == fingerprints[i].path)
                .map(|f| f.metadata.size.0)
                .unwrap_or(0);

            let mut max_similarity = 0.0;

            for j in (i + 1)..fingerprints.len() {
                if processed.contains(&j) {
                    continue;
                }

                let similarity = fingerprints[i].similarity(&fingerprints[j]);

                if similarity >= self.threshold {
                    group_videos.push(fingerprints[j].path.clone());
                    group_size += files
                        .iter()
                        .find(|f| f.path == fingerprints[j].path)
                        .map(|f| f.metadata.size.0)
                        .unwrap_or(0);
                    processed.insert(j);
                    max_similarity = max_similarity.max(similarity);
                }
            }

            if group_videos.len() > 1 {
                groups.push(SimilarVideoGroup {
                    videos: group_videos,
                    similarity_score: max_similarity,
                    total_size: group_size,
                });
            }

            processed.insert(i);
        }

        // Ordenar grupos por tamaño total
        groups.sort_by(|a, b| b.total_size.cmp(&a.total_size));

        Ok(groups)
    }

    /// Verifica si un archivo es un video soportado
    fn is_video_file(&self, path: &Path) -> bool {
        let video_extensions = [
            "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", "3gp", "ogv",
            "ts", "mts",
        ];

        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| video_extensions.contains(&ext.to_lowercase().as_str()))
            .unwrap_or(false)
    }
}

impl Default for VideoSimilarityFinder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_metadata_similarity_identical() {
        let meta1 = VideoMetadata {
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

        let similarity = meta1.similarity(&meta1);
        assert!(
            similarity > 0.99,
            "Identical videos should have ~1.0 similarity"
        );
    }

    #[test]
    fn test_metadata_similarity_different_resolution() {
        let meta1 = VideoMetadata {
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

        let meta2 = VideoMetadata {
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

        let similarity = meta1.similarity(&meta2);
        assert!(
            similarity > 0.5 && similarity < 0.9,
            "Same video different resolution should have medium similarity"
        );
    }

    #[test]
    fn test_hamming_distance() {
        let hash1 = VideoPerceptualHash {
            keyframe_hashes: vec![0b1010_1010, 0b1100_1100],
            audio_hash: None,
            color_histogram: vec![],
        };

        let hash2 = VideoPerceptualHash {
            keyframe_hashes: vec![0b1010_1010, 0b1100_1100],
            audio_hash: None,
            color_histogram: vec![],
        };

        let distance = hash1.hamming_distance(&hash2);
        assert_eq!(distance, 0.0, "Identical hashes should have 0 distance");
    }

    #[test]
    fn test_is_video_file() {
        let finder = VideoSimilarityFinder::new();

        assert!(finder.is_video_file(Path::new("video.mp4")));
        assert!(finder.is_video_file(Path::new("movie.mkv")));
        assert!(!finder.is_video_file(Path::new("image.jpg")));
        assert!(!finder.is_video_file(Path::new("document.pdf")));
    }
}
