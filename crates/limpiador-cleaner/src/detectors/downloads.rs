/*!
# Downloads Detector

Detecta descargas antiguas que nunca han sido abiertas o utilizadas.
*/

use crate::detectors::{get_file_size, get_last_accessed, get_last_modified};
use crate::protection::PathProtection;
use crate::{CleanCategory, CleanReason, CleanableDetector, CleanableFile};
use limpiador_core::Result;
use std::path::{Path, PathBuf};

pub struct DownloadsDetector {
    min_age_days: u32,
}

impl DownloadsDetector {
    pub fn new() -> Self {
        Self {
            min_age_days: 90, // Descargas de más de 90 días
        }
    }

    pub fn with_min_age(mut self, days: u32) -> Self {
        self.min_age_days = days;
        self
    }

    fn get_downloads_directory(&self) -> Option<PathBuf> {
        dirs::download_dir()
    }

    fn was_never_opened(&self, path: &Path) -> bool {
        // Comparar tiempo de acceso vs tiempo de modificación
        // Si nunca fue accedido después de ser descargado, probablemente no se usó

        let last_modified = get_last_modified(path);
        let last_accessed = get_last_accessed(path);

        if let Some(accessed) = last_accessed {
            // Si el acceso es igual o muy cercano a la modificación, probablemente nunca se abrió
            let diff = (accessed - last_modified).abs();
            diff < 60 // Menos de 60 segundos de diferencia
        } else {
            // Sin info de acceso, asumir que no se abrió
            true
        }
    }

    fn is_old_enough(&self, path: &Path) -> bool {
        let now = chrono::Utc::now().timestamp();
        let last_modified = get_last_modified(path);
        let age_seconds = now - last_modified;
        let age_days = (age_seconds / 86400) as u32;

        age_days >= self.min_age_days
    }
}

impl Default for DownloadsDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl CleanableDetector for DownloadsDetector {
    fn category(&self) -> CleanCategory {
        CleanCategory::Downloads
    }

    async fn detect(&self, protection: &PathProtection) -> Result<Vec<CleanableFile>> {
        let mut cleanable = Vec::new();

        let downloads_dir = match self.get_downloads_directory() {
            Some(dir) => dir,
            None => {
                tracing::warn!("Could not determine downloads directory");
                return Ok(cleanable);
            }
        };

        if !downloads_dir.exists() {
            tracing::warn!("Downloads directory does not exist: {:?}", downloads_dir);
            return Ok(cleanable);
        }

        tracing::info!("Scanning downloads directory: {:?}", downloads_dir);

        // Escanear solo el primer nivel (no recursivo para Downloads)
        if let Ok(entries) = std::fs::read_dir(&downloads_dir) {
            for entry in entries.filter_map(|e| e.ok()) {
                let path = entry.path();

                // Solo archivos, no directorios
                if !path.is_file() {
                    continue;
                }

                // Verificar protección
                if !protection.is_safe_to_clean(&path) {
                    continue;
                }

                // Verificar edad
                if !self.is_old_enough(&path) {
                    continue;
                }

                let never_opened = self.was_never_opened(&path);
                let size = get_file_size(&path);
                let last_modified = get_last_modified(&path);
                let last_accessed = get_last_accessed(&path);
                let age_days = ((chrono::Utc::now().timestamp() - last_modified) / 86400) as u32;

                let cleanable_file = CleanableFile {
                    path,
                    size,
                    category: CleanCategory::Downloads,
                    reason: CleanReason::UnusedDownload {
                        age_days,
                        never_opened,
                    },
                    last_modified,
                    last_accessed,
                    metadata: if never_opened {
                        Some("Never opened".to_string())
                    } else {
                        Some("Old download".to_string())
                    },
                };

                cleanable.push(cleanable_file);
            }
        }

        tracing::info!("Found {} old download files", cleanable.len());
        Ok(cleanable)
    }

    fn is_cleanable(&self, path: &Path) -> bool {
        // Verificar si está en el directorio de descargas
        if let Some(downloads) = self.get_downloads_directory() {
            path.starts_with(&downloads)
        } else {
            false
        }
    }

    fn description(&self) -> &str {
        "Old files in Downloads folder that were never opened"
    }

    fn typical_savings_mb(&self) -> u64 {
        2000 // Downloads pueden ser muy grandes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detector_category() {
        let detector = DownloadsDetector::new();
        assert_eq!(detector.category(), CleanCategory::Downloads);
    }

    #[test]
    fn test_with_min_age() {
        let detector = DownloadsDetector::new().with_min_age(180);
        assert_eq!(detector.min_age_days, 180);
    }
}
