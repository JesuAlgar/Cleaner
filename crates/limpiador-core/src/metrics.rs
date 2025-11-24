/*!
# Metrics

Sistema de métricas para reportar progreso y resultados.
100% local, sin telemetría.
*/

use crate::types::FileSize;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Métricas de escaneo
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanMetrics {
    pub files_scanned: u64,
    pub directories_scanned: u64,
    pub total_size: FileSize,
    pub symlinks_found: u64,
    pub hardlinks_found: u64,
    pub errors: u64,
    pub duration: Option<Duration>,
    pub scan_speed: Option<f64>, // archivos por segundo
}

impl ScanMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn finalize(&mut self, duration: Duration) {
        self.duration = Some(duration);
        let secs = duration.as_secs_f64();
        if secs > 0.0 {
            self.scan_speed = Some(self.files_scanned as f64 / secs);
        }
    }
}

/// Métricas de limpieza
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CleanMetrics {
    pub files_removed: u64,
    pub files_quarantined: u64,
    pub space_freed: FileSize,
    pub errors: u64,
    pub duration: Option<Duration>,
}

impl CleanMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_removed(&mut self, size: FileSize) {
        self.files_removed += 1;
        self.space_freed = FileSize(self.space_freed.0 + size.0);
    }

    pub fn add_quarantined(&mut self, size: FileSize) {
        self.files_quarantined += 1;
        self.space_freed = FileSize(self.space_freed.0 + size.0);
    }
}

/// Métricas de compresión
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompressionMetrics {
    pub files_compressed: u64,
    pub original_size: FileSize,
    pub compressed_size: FileSize,
    pub space_saved: FileSize,
    pub average_ratio: f32,
    pub duration: Option<Duration>,
    pub compression_speed: Option<f64>, // MB/s
}

impl CompressionMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_compression(&mut self, original: FileSize, compressed: FileSize) {
        self.files_compressed += 1;
        self.original_size = FileSize(self.original_size.0 + original.0);
        self.compressed_size = FileSize(self.compressed_size.0 + compressed.0);
        self.space_saved = FileSize(self.original_size.0 - self.compressed_size.0);

        if self.original_size.0 > 0 {
            self.average_ratio = self.compressed_size.0 as f32 / self.original_size.0 as f32;
        }
    }

    pub fn finalize(&mut self, duration: Duration) {
        self.duration = Some(duration);
        let secs = duration.as_secs_f64();
        if secs > 0.0 {
            let mb = self.original_size.0 as f64 / (1024.0 * 1024.0);
            self.compression_speed = Some(mb / secs);
        }
    }
}

/// Métricas de duplicados
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DuplicateMetrics {
    pub duplicate_groups: u64,
    pub total_duplicates: u64,
    pub potential_savings: FileSize,
    pub exact_duplicates: u64,
    pub similar_items: u64,
}

impl DuplicateMetrics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_group(&mut self, group_size: u64, potential_savings: FileSize, is_exact: bool) {
        self.duplicate_groups += 1;
        self.total_duplicates += group_size;
        self.potential_savings = FileSize(self.potential_savings.0 + potential_savings.0);

        if is_exact {
            self.exact_duplicates += group_size;
        } else {
            self.similar_items += group_size;
        }
    }
}

/// Resumen general de todas las operaciones
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    pub scan: Option<ScanMetrics>,
    pub clean: Option<CleanMetrics>,
    pub compression: Option<CompressionMetrics>,
    pub duplicates: Option<DuplicateMetrics>,
}

impl Summary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn total_space_saved(&self) -> FileSize {
        let mut total = 0u64;

        if let Some(clean) = &self.clean {
            total += clean.space_freed.0;
        }

        if let Some(compress) = &self.compression {
            total += compress.space_saved.0;
        }

        FileSize(total)
    }
}
