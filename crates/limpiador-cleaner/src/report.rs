/*!
# Reporting

Generación de reportes detallados de operaciones de limpieza.
*/

use crate::{CleanCategory, CleanableFile};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Duration;

/// Reporte completo de una operación de limpieza
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanReport {
    /// Estadísticas generales
    pub stats: CleanStats,
    /// Estadísticas por categoría
    pub by_category: HashMap<CleanCategory, CategoryStats>,
    /// Duración de la operación
    pub duration: Duration,
    /// Modo dry-run
    pub dry_run: bool,
    /// Timestamp de cuando se generó el reporte
    pub timestamp: i64,
    /// Archivos que fallaron al limpiarse
    pub failed_files: Vec<FailedFile>,
}

impl CleanReport {
    pub fn new(dry_run: bool) -> Self {
        Self {
            stats: CleanStats::default(),
            by_category: HashMap::new(),
            duration: Duration::from_secs(0),
            dry_run,
            timestamp: chrono::Utc::now().timestamp(),
            failed_files: Vec::new(),
        }
    }

    /// Genera un resumen legible del reporte
    pub fn summary(&self) -> String {
        let mode = if self.dry_run { "[DRY RUN]" } else { "" };

        format!(
            "{} Cleaned {} files ({}) in {:.2}s\n\
             Space freed: {}\n\
             Success rate: {:.1}%\n\
             Categories processed: {}",
            mode,
            self.stats.files_cleaned,
            human_bytes(self.stats.total_size_cleaned),
            self.duration.as_secs_f64(),
            human_bytes(self.stats.space_freed),
            self.stats.success_rate(),
            self.by_category.len()
        )
    }

    /// Genera un reporte detallado por categoría
    pub fn detailed_summary(&self) -> String {
        let mut output = self.summary();
        output.push_str("\n\nBy Category:\n");

        for (category, stats) in &self.by_category {
            output.push_str(&format!(
                "  - {}: {} files, {}\n",
                category.name(),
                stats.files_processed,
                human_bytes(stats.size_freed)
            ));
        }

        if !self.failed_files.is_empty() {
            output.push_str(&format!(
                "\nFailed to clean {} files:\n",
                self.failed_files.len()
            ));
            for failed in self.failed_files.iter().take(10) {
                output.push_str(&format!("  - {:?}: {}\n", failed.path, failed.reason));
            }
        }

        output
    }

    /// Exporta el reporte a JSON
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Exporta el reporte a YAML
    pub fn to_yaml(&self) -> Result<String, serde_yaml::Error> {
        serde_yaml::to_string(self)
    }
}

/// Estadísticas generales de limpieza
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CleanStats {
    /// Archivos detectados como limpiables
    pub files_found: usize,
    /// Archivos efectivamente limpiados
    pub files_cleaned: usize,
    /// Archivos que fallaron al limpiarse
    pub files_failed: usize,
    /// Tamaño total de archivos limpiables
    pub total_size_found: u64,
    /// Tamaño total realmente limpiado
    pub total_size_cleaned: u64,
    /// Espacio liberado en disco (puede diferir por compresión del FS)
    pub space_freed: u64,
}

impl CleanStats {
    /// Tasa de éxito en porcentaje
    pub fn success_rate(&self) -> f64 {
        if self.files_found == 0 {
            return 100.0;
        }
        (self.files_cleaned as f64 / self.files_found as f64) * 100.0
    }

    /// Espacio potencial que se puede liberar
    pub fn potential_savings(&self) -> u64 {
        self.total_size_found - self.total_size_cleaned
    }
}

/// Estadísticas por categoría
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CategoryStats {
    /// Archivos procesados en esta categoría
    pub files_processed: usize,
    /// Archivos limpiados exitosamente
    pub files_cleaned: usize,
    /// Tamaño total procesado
    pub size_processed: u64,
    /// Tamaño liberado
    pub size_freed: u64,
}

/// Información de un archivo que falló al limpiarse
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailedFile {
    /// Path del archivo
    pub path: std::path::PathBuf,
    /// Razón del fallo
    pub reason: String,
}

/// Builder para construir reportes incrementalmente
pub struct CleanReportBuilder {
    report: CleanReport,
    start_time: std::time::Instant,
}

impl CleanReportBuilder {
    pub fn new(dry_run: bool) -> Self {
        Self {
            report: CleanReport::new(dry_run),
            start_time: std::time::Instant::now(),
        }
    }

    /// Registra archivos encontrados
    pub fn add_found_files(&mut self, files: &[CleanableFile]) {
        self.report.stats.files_found += files.len();
        self.report.stats.total_size_found += files.iter().map(|f| f.size).sum::<u64>();

        // Actualizar estadísticas por categoría
        for file in files {
            let cat_stats = self
                .report
                .by_category
                .entry(file.category)
                .or_insert_with(CategoryStats::default);

            cat_stats.files_processed += 1;
            cat_stats.size_processed += file.size;
        }
    }

    /// Registra un archivo limpiado exitosamente
    pub fn add_cleaned_file(&mut self, file: &CleanableFile, size_freed: u64) {
        self.report.stats.files_cleaned += 1;
        self.report.stats.total_size_cleaned += file.size;
        self.report.stats.space_freed += size_freed;

        // Actualizar categoría
        if let Some(cat_stats) = self.report.by_category.get_mut(&file.category) {
            cat_stats.files_cleaned += 1;
            cat_stats.size_freed += size_freed;
        }
    }

    /// Registra un archivo que falló al limpiarse
    pub fn add_failed_file(&mut self, path: std::path::PathBuf, reason: String) {
        self.report.stats.files_failed += 1;
        self.report.failed_files.push(FailedFile { path, reason });
    }

    /// Finaliza y retorna el reporte completo
    pub fn build(mut self) -> CleanReport {
        self.report.duration = self.start_time.elapsed();
        self.report
    }
}

/// Convierte bytes a formato legible
fn human_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;

    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }

    if unit_idx == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.2} {}", size, UNITS[unit_idx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CleanReason;
    use std::path::PathBuf;

    fn create_test_file(size: u64, category: CleanCategory) -> CleanableFile {
        CleanableFile {
            path: PathBuf::from("/test/file.txt"),
            size,
            category,
            reason: CleanReason::SystemTemp,
            last_modified: 0,
            last_accessed: None,
            metadata: None,
        }
    }

    #[test]
    fn test_report_builder() {
        let mut builder = CleanReportBuilder::new(false);

        let files = vec![
            create_test_file(1024, CleanCategory::TempFiles),
            create_test_file(2048, CleanCategory::BrowserCache),
        ];

        builder.add_found_files(&files);
        builder.add_cleaned_file(&files[0], 1024);
        builder.add_cleaned_file(&files[1], 2048);

        let report = builder.build();

        assert_eq!(report.stats.files_found, 2);
        assert_eq!(report.stats.files_cleaned, 2);
        assert_eq!(report.stats.total_size_found, 3072);
        assert_eq!(report.stats.space_freed, 3072);
    }

    #[test]
    fn test_success_rate() {
        let mut stats = CleanStats::default();
        stats.files_found = 100;
        stats.files_cleaned = 95;

        assert_eq!(stats.success_rate(), 95.0);
    }

    #[test]
    fn test_category_stats() {
        let mut builder = CleanReportBuilder::new(false);

        let files = vec![
            create_test_file(1000, CleanCategory::TempFiles),
            create_test_file(2000, CleanCategory::TempFiles),
            create_test_file(3000, CleanCategory::BrowserCache),
        ];

        builder.add_found_files(&files);

        assert_eq!(builder.report.by_category.len(), 2);
        assert_eq!(
            builder.report.by_category[&CleanCategory::TempFiles].files_processed,
            2
        );
        assert_eq!(
            builder.report.by_category[&CleanCategory::BrowserCache].files_processed,
            1
        );
    }

    #[test]
    fn test_failed_files() {
        let mut builder = CleanReportBuilder::new(false);

        builder.add_failed_file(
            PathBuf::from("/test/locked.txt"),
            "File is locked".to_string(),
        );

        let report = builder.build();

        assert_eq!(report.stats.files_failed, 1);
        assert_eq!(report.failed_files.len(), 1);
        assert_eq!(report.failed_files[0].reason, "File is locked");
    }

    #[test]
    fn test_human_bytes() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1024), "1.00 KB");
        assert_eq!(human_bytes(1024 * 1024), "1.00 MB");
        assert_eq!(human_bytes(1536 * 1024 * 1024), "1.50 GB");
    }
}
