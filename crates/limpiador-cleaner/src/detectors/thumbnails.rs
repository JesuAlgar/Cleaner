/*!
# Thumbnails Detector

Detecta y limpia caches de miniaturas de imágenes.
Soporta: Windows, macOS, Linux
*/

use crate::detectors::{get_file_size, get_last_accessed, get_last_modified, scan_directory};
use crate::protection::PathProtection;
use crate::{CleanCategory, CleanReason, CleanableDetector, CleanableFile};
use limpiador_core::Result;
use std::path::{Path, PathBuf};

pub struct ThumbnailsDetector;

impl ThumbnailsDetector {
    pub fn new() -> Self {
        Self
    }

    fn get_thumbnail_directories(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            if let Some(data_dir) = dirs::data_local_dir() {
                // Windows Explorer thumbnails
                paths.push(data_dir.join("Microsoft\\Windows\\Explorer"));
                paths.push(data_dir.join("IconCache.db"));
            }

            // Old Windows thumbnail cache
            if let Some(home) = dirs::home_dir() {
                paths.push(
                    home.join("AppData\\Local\\Microsoft\\Windows\\Explorer\\thumbcache_*.db"),
                );
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(home) = dirs::home_dir() {
                paths.push(home.join("Library/Caches/com.apple.iconservices"));
                paths.push(home.join("Library/Caches/com.apple.ImageIO"));
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(cache) = dirs::cache_dir() {
                paths.push(cache.join("thumbnails"));
            }

            if let Some(home) = dirs::home_dir() {
                paths.push(home.join(".thumbnails"));
                paths.push(home.join(".cache/thumbnails"));
            }
        }

        paths
    }
}

impl Default for ThumbnailsDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl CleanableDetector for ThumbnailsDetector {
    fn category(&self) -> CleanCategory {
        CleanCategory::Thumbnails
    }

    async fn detect(&self, protection: &PathProtection) -> Result<Vec<CleanableFile>> {
        let mut cleanable = Vec::new();
        let thumb_dirs = self.get_thumbnail_directories();

        tracing::info!("Scanning {} thumbnail cache locations", thumb_dirs.len());

        for thumb_dir in thumb_dirs {
            if !thumb_dir.exists() {
                continue;
            }

            let files = scan_directory(&thumb_dir, protection, Some(10));

            for file_path in files {
                let size = get_file_size(&file_path);
                let last_modified = get_last_modified(&file_path);
                let last_accessed = get_last_accessed(&file_path);

                let cleanable_file = CleanableFile {
                    path: file_path,
                    size,
                    category: CleanCategory::Thumbnails,
                    reason: CleanReason::ThumbnailCache,
                    last_modified,
                    last_accessed,
                    metadata: None,
                };

                cleanable.push(cleanable_file);
            }
        }

        tracing::info!("Found {} cleanable thumbnail files", cleanable.len());
        Ok(cleanable)
    }

    fn is_cleanable(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy().to_lowercase();

        let indicators = vec!["thumbnails", "thumbcache", "iconcache", "iconservices"];

        indicators.iter().any(|ind| path_str.contains(ind))
    }

    fn description(&self) -> &str {
        "Thumbnail cache files that can be safely regenerated"
    }

    fn typical_savings_mb(&self) -> u64 {
        200
    }
}
