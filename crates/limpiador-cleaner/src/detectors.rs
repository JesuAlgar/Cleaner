/*!
# Detectores de archivos limpiables

Implementaciones concretas de detectores para cada categoría de limpieza.
Cada detector contiene reglas curadas manualmente y optimizadas.
*/

mod app_cache;
mod browser_cache;
mod downloads;
mod old_logs;
mod temp_files;
mod thumbnails;
mod uninstall_leftovers;

pub use app_cache::AppCacheDetector;
pub use browser_cache::BrowserCacheDetector;
pub use downloads::DownloadsDetector;
pub use old_logs::OldLogsDetector;
pub use temp_files::TempFilesDetector;
pub use thumbnails::ThumbnailsDetector;
pub use uninstall_leftovers::UninstallLeftoversDetector;

use crate::protection::PathProtection;
use std::path::Path;

/// Helper para obtener el tamaño de un archivo
pub(crate) fn get_file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

/// Helper para obtener el timestamp de última modificación
pub(crate) fn get_last_modified(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .and_then(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
        })
        .unwrap_or(0)
}

/// Helper para obtener el timestamp de último acceso
pub(crate) fn get_last_accessed(path: &Path) -> Option<i64> {
    std::fs::metadata(path)
        .and_then(|m| m.accessed())
        .and_then(|t| {
            t.duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
        })
        .ok()
}

/// Helper para escanear directorios recursivamente
pub(crate) fn scan_directory(
    root: &Path,
    protection: &PathProtection,
    max_depth: Option<usize>,
) -> Vec<std::path::PathBuf> {
    if !root.exists() || !protection.is_safe_to_clean(root) {
        return Vec::new();
    }

    let walker = walkdir::WalkDir::new(root)
        .follow_links(false)
        .max_depth(max_depth.unwrap_or(usize::MAX));

    walker
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.path().to_path_buf())
        .filter(|p| protection.is_safe_to_clean(p))
        .collect()
}
