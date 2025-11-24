/*!
# Usage Analysis Module

Analiza patrones de uso de archivos para identificar:
- Archivos menos usados
- Carpetas con bajo uso
- Candidatos para archivar
- Patrones de acceso
*/

use chrono::{DateTime, Duration, Utc};
use limpiador_core::{FileEntry, FileSize, Result as CoreResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tracing::{debug, info};

/// Configuración para análisis de uso
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageAnalyzerConfig {
    /// Días sin acceso para considerar "sin uso"
    pub unused_days_threshold: u32,

    /// Tamaño mínimo para considerar archivar (bytes)
    pub min_size_for_archival: u64,

    /// Número de resultados a retornar en rankings
    pub top_results_limit: usize,
}

impl Default for UsageAnalyzerConfig {
    fn default() -> Self {
        Self {
            unused_days_threshold: 180,              // 6 meses
            min_size_for_archival: 10 * 1024 * 1024, // 10 MB
            top_results_limit: 100,
        }
    }
}

/// Información de uso de un archivo
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileUsageInfo {
    pub file: FileEntry,
    pub days_since_accessed: u32,
    pub days_since_modified: u32,
    pub access_frequency: AccessFrequency,
    pub archival_priority: ArchivalPriority,
}

/// Frecuencia de acceso estimada
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AccessFrequency {
    VeryFrequent, // < 7 días
    Frequent,     // < 30 días
    Occasional,   // < 90 días
    Rare,         // < 180 días
    VeryRare,     // >= 180 días
}

/// Prioridad de archivado
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum ArchivalPriority {
    Low,
    Medium,
    High,
    Critical,
}

/// Información de uso de un directorio
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryUsageInfo {
    pub path: PathBuf,
    pub total_files: usize,
    pub total_size: u64,
    pub unused_files: usize,
    pub unused_size: u64,
    pub avg_days_since_access: f64,
    pub archival_score: f32, // 0.0-1.0, donde 1.0 = muy candidato
}

/// Candidato para archivar
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivalCandidate {
    pub file: FileEntry,
    pub reason: String,
    pub days_unused: u32,
    pub potential_savings: u64,
    pub priority: ArchivalPriority,
}

/// Reporte de análisis de uso
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageReport {
    pub least_used_files: Vec<FileUsageInfo>,
    pub least_used_directories: Vec<DirectoryUsageInfo>,
    pub archival_candidates: Vec<ArchivalCandidate>,
    pub total_unused_size: u64,
    pub total_files_analyzed: usize,
}

/// Analizador de uso de archivos
pub struct UsageAnalyzer {
    config: UsageAnalyzerConfig,
}

impl UsageAnalyzer {
    pub fn new(config: UsageAnalyzerConfig) -> Self {
        Self { config }
    }

    /// Genera reporte completo de uso
    pub fn generate_report(&self, files: &[FileEntry]) -> CoreResult<UsageReport> {
        info!("Generando reporte de uso para {} archivos", files.len());

        let usage_info: Vec<FileUsageInfo> = files
            .iter()
            .map(|file| self.analyze_file_usage(file))
            .collect();

        // Archivos menos usados (ordenados por días sin acceso)
        let mut least_used_files = usage_info.clone();
        least_used_files.sort_by(|a, b| b.days_since_accessed.cmp(&a.days_since_accessed));
        least_used_files.truncate(self.config.top_results_limit);

        // Directorios menos usados
        let least_used_directories = self.analyze_directory_usage(files);

        // Candidatos para archivar
        let archival_candidates = self.find_archival_candidates(&usage_info);

        // Calcular tamaño total sin uso
        let total_unused_size: u64 = usage_info
            .iter()
            .filter(|info| info.days_since_accessed >= self.config.unused_days_threshold)
            .map(|info| info.file.metadata.size.0)
            .sum();

        Ok(UsageReport {
            least_used_files,
            least_used_directories,
            archival_candidates,
            total_unused_size,
            total_files_analyzed: files.len(),
        })
    }

    /// Analiza el uso de un archivo individual
    fn analyze_file_usage(&self, file: &FileEntry) -> FileUsageInfo {
        let now = Utc::now();

        let days_since_accessed = file
            .metadata
            .accessed_time
            .and_then(|ts| ts.to_datetime())
            .map(|dt| (now - dt).num_days() as u32)
            .unwrap_or(0);

        let days_since_modified = file
            .metadata
            .modified_time
            .to_datetime()
            .map(|dt| (now - dt).num_days() as u32)
            .unwrap_or(0);

        let access_frequency = self.calculate_access_frequency(days_since_accessed);
        let archival_priority = self.calculate_archival_priority(
            days_since_accessed,
            days_since_modified,
            file.metadata.size.0,
        );

        FileUsageInfo {
            file: file.clone(),
            days_since_accessed,
            days_since_modified,
            access_frequency,
            archival_priority,
        }
    }

    /// Calcula la frecuencia de acceso basada en días
    fn calculate_access_frequency(&self, days: u32) -> AccessFrequency {
        match days {
            0..=7 => AccessFrequency::VeryFrequent,
            8..=30 => AccessFrequency::Frequent,
            31..=90 => AccessFrequency::Occasional,
            91..=180 => AccessFrequency::Rare,
            _ => AccessFrequency::VeryRare,
        }
    }

    /// Calcula la prioridad de archivado
    fn calculate_archival_priority(
        &self,
        days_since_accessed: u32,
        days_since_modified: u32,
        size: u64,
    ) -> ArchivalPriority {
        // Factores: antigüedad de acceso, antigüedad de modificación, tamaño

        let age_score = if days_since_accessed > 365 {
            3
        } else if days_since_accessed > 180 {
            2
        } else if days_since_accessed > 90 {
            1
        } else {
            0
        };

        let modification_score = if days_since_modified > 365 {
            2
        } else if days_since_modified > 180 {
            1
        } else {
            0
        };

        let size_score = if size > 100 * 1024 * 1024 {
            2 // >100MB
        } else if size > 10 * 1024 * 1024 {
            1 // >10MB
        } else {
            0
        };

        let total_score = age_score + modification_score + size_score;

        match total_score {
            0..=2 => ArchivalPriority::Low,
            3..=4 => ArchivalPriority::Medium,
            5..=6 => ArchivalPriority::High,
            _ => ArchivalPriority::Critical,
        }
    }

    /// Analiza el uso de directorios
    fn analyze_directory_usage(&self, files: &[FileEntry]) -> Vec<DirectoryUsageInfo> {
        let mut dir_stats: HashMap<PathBuf, Vec<&FileEntry>> = HashMap::new();

        // Agrupar archivos por directorio
        for file in files {
            if let Some(parent) = file.path.as_path().parent() {
                dir_stats
                    .entry(parent.to_path_buf())
                    .or_default()
                    .push(file);
            }
        }

        let now = Utc::now();

        let mut directory_usage: Vec<DirectoryUsageInfo> = dir_stats
            .into_iter()
            .map(|(path, files)| {
                let total_files = files.len();
                let total_size: u64 = files.iter().map(|f| f.metadata.size.0).sum();

                let unused_files = files
                    .iter()
                    .filter(|f| {
                        f.metadata
                            .accessed_time
                            .and_then(|ts| ts.to_datetime())
                            .map(|dt| {
                                (now - dt).num_days() as u32 >= self.config.unused_days_threshold
                            })
                            .unwrap_or(false)
                    })
                    .count();

                let unused_size: u64 = files
                    .iter()
                    .filter(|f| {
                        f.metadata
                            .accessed_time
                            .and_then(|ts| ts.to_datetime())
                            .map(|dt| {
                                (now - dt).num_days() as u32 >= self.config.unused_days_threshold
                            })
                            .unwrap_or(false)
                    })
                    .map(|f| f.metadata.size.0)
                    .sum();

                let avg_days_since_access: f64 = files
                    .iter()
                    .filter_map(|f| {
                        f.metadata
                            .accessed_time
                            .and_then(|ts| ts.to_datetime())
                            .map(|dt| (now - dt).num_days() as f64)
                    })
                    .sum::<f64>()
                    / total_files.max(1) as f64;

                // Score de archivado: % de archivos sin uso + % de tamaño sin uso
                let archival_score = if total_files > 0 && total_size > 0 {
                    let file_ratio = unused_files as f32 / total_files as f32;
                    let size_ratio = unused_size as f32 / total_size as f32;
                    (file_ratio + size_ratio) / 2.0
                } else {
                    0.0
                };

                DirectoryUsageInfo {
                    path,
                    total_files,
                    total_size,
                    unused_files,
                    unused_size,
                    avg_days_since_access,
                    archival_score,
                }
            })
            .collect();

        // Ordenar por score de archivado descendente
        directory_usage.sort_by(|a, b| {
            b.archival_score
                .partial_cmp(&a.archival_score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        directory_usage.truncate(self.config.top_results_limit);
        directory_usage
    }

    /// Encuentra candidatos para archivar
    fn find_archival_candidates(&self, usage_info: &[FileUsageInfo]) -> Vec<ArchivalCandidate> {
        let mut candidates: Vec<ArchivalCandidate> = usage_info
            .iter()
            .filter(|info| {
                // Filtros para candidatos de archivado
                info.days_since_accessed >= self.config.unused_days_threshold
                    && info.file.metadata.size.0 >= self.config.min_size_for_archival
            })
            .map(|info| {
                let reason = format!(
                    "Sin acceso por {} días, tamaño: {}",
                    info.days_since_accessed,
                    Self::format_size(info.file.metadata.size.0)
                );

                ArchivalCandidate {
                    file: info.file.clone(),
                    reason,
                    days_unused: info.days_since_accessed,
                    potential_savings: info.file.metadata.size.0,
                    priority: info.archival_priority.clone(),
                }
            })
            .collect();

        // Ordenar por prioridad (descendente) y tamaño (descendente)
        candidates.sort_by(|a, b| {
            b.priority
                .cmp(&a.priority)
                .then_with(|| b.potential_savings.cmp(&a.potential_savings))
        });

        candidates.truncate(self.config.top_results_limit);
        candidates
    }

    /// Formatea tamaño de archivo
    fn format_size(bytes: u64) -> String {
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

    /// Filtra solo archivos sin uso
    pub fn get_unused_files(&self, files: &[FileEntry]) -> Vec<FileEntry> {
        let now = Utc::now();

        files
            .iter()
            .filter(|file| {
                file.metadata
                    .accessed_time
                    .and_then(|ts| ts.to_datetime())
                    .map(|dt| (now - dt).num_days() as u32 >= self.config.unused_days_threshold)
                    .unwrap_or(false)
            })
            .cloned()
            .collect()
    }

    /// Calcula espacio recuperable archivando
    pub fn calculate_archival_savings(&self, files: &[FileEntry]) -> u64 {
        let unused = self.get_unused_files(files);
        unused.iter().map(|f| f.metadata.size.0).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_access_frequency() {
        let analyzer = UsageAnalyzer::new(UsageAnalyzerConfig::default());

        assert_eq!(
            analyzer.calculate_access_frequency(5),
            AccessFrequency::VeryFrequent
        );
        assert_eq!(
            analyzer.calculate_access_frequency(15),
            AccessFrequency::Frequent
        );
        assert_eq!(
            analyzer.calculate_access_frequency(60),
            AccessFrequency::Occasional
        );
        assert_eq!(
            analyzer.calculate_access_frequency(120),
            AccessFrequency::Rare
        );
        assert_eq!(
            analyzer.calculate_access_frequency(200),
            AccessFrequency::VeryRare
        );
    }

    #[test]
    fn test_archival_priority() {
        let analyzer = UsageAnalyzer::new(UsageAnalyzerConfig::default());

        // Archivo muy viejo y grande = alta prioridad
        let priority = analyzer.calculate_archival_priority(400, 400, 200 * 1024 * 1024);
        assert_eq!(priority, ArchivalPriority::Critical);

        // Archivo reciente = baja prioridad
        let priority = analyzer.calculate_archival_priority(10, 10, 1024);
        assert_eq!(priority, ArchivalPriority::Low);
    }
}
