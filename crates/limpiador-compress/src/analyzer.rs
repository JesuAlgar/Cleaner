/*!
# Compression Analyzer

Analiza archivos y sugiere candidatos para compresión basándose en:
- Tamaño del archivo
- Tipo de archivo (ya comprimido vs comprimible)
- Edad del archivo (menos usados)
- Potencial de ahorro de espacio
*/

use limpiador_core::{FileEntry, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tracing::info;

/// Configuración para el analizador de compresión
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionAnalyzerConfig {
    /// Tamaño mínimo de archivo para considerar compresión (bytes)
    pub min_file_size: u64,

    /// Días sin modificación para considerar candidato
    pub min_days_old: u32,

    /// Ratio mínimo estimado de ahorro (0.0-1.0)
    pub min_savings_ratio: f32,
}

impl Default for CompressionAnalyzerConfig {
    fn default() -> Self {
        Self {
            min_file_size: 1024 * 1024, // 1 MB
            min_days_old: 90,           // 3 meses
            min_savings_ratio: 0.2,     // 20% de ahorro mínimo
        }
    }
}

/// Candidato para compresión
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionCandidate {
    pub file: FileEntry,
    pub estimated_compressed_size: u64,
    pub estimated_savings: u64,
    pub savings_ratio: f32,
    pub recommended_format: String,
    pub reason: String,
}

/// Reporte de análisis de compresión
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionReport {
    pub candidates: Vec<CompressionCandidate>,
    pub total_original_size: u64,
    pub total_estimated_savings: u64,
    pub total_files: usize,
}

/// Tipos de archivo que ya están comprimidos (no vale la pena comprimir)
const ALREADY_COMPRESSED_EXTENSIONS: &[&str] = &[
    // Imágenes
    "jpg", "jpeg", "png", "gif", "webp", // Videos
    "mp4", "mkv", "avi", "mov", "wmv", "flv", "webm", "m4v", "mpg", "mpeg", // Audio
    "mp3", "m4a", "aac", "ogg", "opus", // Archivos comprimidos
    "zip", "rar", "7z", "gz", "bz2", "xz", "tar", // Ejecutables/binarios comprimidos
    "exe", "dll", "apk", "jar",
];

/// Tipos de archivo altamente comprimibles
const HIGHLY_COMPRESSIBLE_EXTENSIONS: &[&str] = &[
    // Texto
    "txt", "log", "csv", "json", "xml", "yaml", "toml", "md", "rst", // Código fuente
    "rs", "py", "js", "ts", "java", "c", "cpp", "h", "hpp", "go", "rb", "php",
    // Documentos
    "html", "css", "svg", "rtf", // Datos
    "sql", "db", "sqlite",
];

/// Analizador de compresión inteligente
pub struct CompressionAnalyzer {
    config: CompressionAnalyzerConfig,
}

impl CompressionAnalyzer {
    pub fn new(config: CompressionAnalyzerConfig) -> Self {
        Self { config }
    }

    /// Analiza archivos y genera reporte con sugerencias
    pub fn analyze_files(&self, files: &[FileEntry]) -> Result<CompressionReport> {
        info!("Analizando {} archivos para compresión", files.len());

        let candidates: Vec<CompressionCandidate> = files
            .iter()
            .filter_map(|file| self.evaluate_file(file))
            .collect();

        let total_original_size: u64 = candidates.iter().map(|c| c.file.metadata.size.0).sum();
        let total_estimated_savings: u64 = candidates.iter().map(|c| c.estimated_savings).sum();
        let total_files = candidates.len();

        info!(
            "Encontrados {} candidatos para compresión, ahorro potencial: {} bytes",
            total_files, total_estimated_savings
        );

        Ok(CompressionReport {
            candidates,
            total_original_size,
            total_estimated_savings,
            total_files,
        })
    }

    /// Evalúa si un archivo es candidato para compresión
    fn evaluate_file(&self, file: &FileEntry) -> Option<CompressionCandidate> {
        let size = file.metadata.size.0;

        // Filtro 1: Tamaño mínimo
        if size < self.config.min_file_size {
            return None;
        }

        // Filtro 2: Ya está comprimido
        if self.is_already_compressed(&file.path.as_path()) {
            return None;
        }

        // Filtro 3: Edad del archivo
        if let Some(modified) = file.metadata.modified_time.to_datetime() {
            let now = chrono::Utc::now();
            let age_days = (now - modified).num_days();

            if age_days < self.config.min_days_old as i64 {
                return None;
            }
        }

        // Estimar ratio de compresión
        let estimated_ratio = self.estimate_compression_ratio(&file.path.as_path());
        let estimated_compressed_size = (size as f32 * estimated_ratio) as u64;
        let estimated_savings = size.saturating_sub(estimated_compressed_size);
        let savings_ratio = estimated_savings as f32 / size as f32;

        // Filtro 4: Ahorro mínimo
        if savings_ratio < self.config.min_savings_ratio {
            return None;
        }

        let (recommended_format, reason) = self.recommend_format(&file.path.as_path());

        Some(CompressionCandidate {
            file: file.clone(),
            estimated_compressed_size,
            estimated_savings,
            savings_ratio,
            recommended_format,
            reason,
        })
    }

    /// Verifica si el archivo ya está comprimido
    fn is_already_compressed(&self, path: &Path) -> bool {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            ALREADY_COMPRESSED_EXTENSIONS.contains(&ext.to_lowercase().as_str())
        } else {
            false
        }
    }

    /// Estima el ratio de compresión basado en el tipo de archivo
    fn estimate_compression_ratio(&self, path: &Path) -> f32 {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let ext = ext.to_lowercase();

            if HIGHLY_COMPRESSIBLE_EXTENSIONS.contains(&ext.as_str()) {
                return 0.2; // 80% de compresión para texto/código
            }

            // Binarios no comprimidos
            if matches!(ext.as_str(), "bin" | "dat" | "raw" | "iso") {
                return 0.6; // 40% de compresión
            }

            // Documentos de Office (ya tienen algo de compresión)
            if matches!(ext.as_str(), "docx" | "xlsx" | "pptx" | "odt" | "ods") {
                return 0.85; // 15% de compresión adicional
            }

            // Audio sin compresión
            if matches!(ext.as_str(), "wav" | "flac" | "ape") {
                return 0.5; // 50% de compresión
            }

            // Imágenes sin compresión
            if matches!(ext.as_str(), "bmp" | "tiff" | "tif" | "raw") {
                return 0.4; // 60% de compresión
            }
        }

        // Por defecto, asumir compresión moderada
        0.7 // 30% de compresión
    }

    /// Recomienda el formato de compresión óptimo
    fn recommend_format(&self, path: &Path) -> (String, String) {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let ext = ext.to_lowercase();

            // Archivos de texto/código: Brotli o LZMA2
            if HIGHLY_COMPRESSIBLE_EXTENSIONS.contains(&ext.as_str()) {
                return (
                    "lzma2".to_string(),
                    "Archivo de texto/código - máxima compresión con LZMA2".to_string(),
                );
            }

            // Archivos grandes (>100MB): LZ4 para velocidad
            if let Ok(metadata) = std::fs::metadata(path) {
                if metadata.len() > 100 * 1024 * 1024 {
                    return (
                        "lz4".to_string(),
                        "Archivo grande - compresión rápida con LZ4".to_string(),
                    );
                }
            }

            // Multimedia sin compresión
            if matches!(ext.as_str(), "wav" | "bmp" | "tiff") {
                return (
                    "zstd".to_string(),
                    "Multimedia sin compresión - balance con Zstd".to_string(),
                );
            }
        }

        // Por defecto: Zstd (buen balance)
        (
            "zstd".to_string(),
            "Formato general - buen balance con Zstd".to_string(),
        )
    }

    /// Calcula ahorros potenciales para un conjunto de archivos
    pub fn calculate_potential_savings(&self, files: &[FileEntry]) -> Result<u64> {
        let report = self.analyze_files(files)?;
        Ok(report.total_estimated_savings)
    }

    /// Filtra solo los mejores candidatos (top N por ahorro)
    pub fn top_candidates(
        &self,
        files: &[FileEntry],
        limit: usize,
    ) -> Result<Vec<CompressionCandidate>> {
        let mut report = self.analyze_files(files)?;

        // Ordenar por ahorro estimado descendente
        report
            .candidates
            .sort_by(|a, b| b.estimated_savings.cmp(&a.estimated_savings));

        report.candidates.truncate(limit);
        Ok(report.candidates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_already_compressed() {
        let analyzer = CompressionAnalyzer::new(CompressionAnalyzerConfig::default());

        assert!(analyzer.is_already_compressed(Path::new("file.zip")));
        assert!(analyzer.is_already_compressed(Path::new("video.mp4")));
        assert!(analyzer.is_already_compressed(Path::new("audio.mp3")));
        assert!(!analyzer.is_already_compressed(Path::new("document.txt")));
    }

    #[test]
    fn test_compression_ratio_estimation() {
        let analyzer = CompressionAnalyzer::new(CompressionAnalyzerConfig::default());

        // Texto debe comprimir bien
        assert!(analyzer.estimate_compression_ratio(Path::new("file.txt")) < 0.5);

        // Audio comprimido no vale la pena
        assert!(analyzer.is_already_compressed(Path::new("audio.mp3")));
    }
}
