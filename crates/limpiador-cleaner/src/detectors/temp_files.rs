/*!
# Temp Files Detector

Detecta y limpia archivos temporales del sistema y aplicaciones.
*/

use crate::detectors::{get_file_size, get_last_accessed, get_last_modified, scan_directory};
use crate::protection::PathProtection;
use crate::{CleanCategory, CleanReason, CleanableDetector, CleanableFile};
use limpiador_core::Result;
use std::path::{Path, PathBuf};

pub struct TempFilesDetector {
    min_age_days: u32,
}

impl TempFilesDetector {
    pub fn new() -> Self {
        Self {
            min_age_days: 1, // Archivos temporales de más de 1 día
        }
    }

    pub fn with_min_age(mut self, days: u32) -> Self {
        self.min_age_days = days;
        self
    }

    /// Retorna los directorios temporales del sistema
    fn get_temp_directories(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();

        // Directorio temporal del sistema
        paths.push(std::env::temp_dir());

        #[cfg(target_os = "windows")]
        {
            // Windows temp directories
            paths.push(PathBuf::from("C:\\Windows\\Temp"));

            if let Ok(windir) = std::env::var("WINDIR") {
                paths.push(PathBuf::from(windir).join("Temp"));
            }

            // User temp
            if let Ok(temp) = std::env::var("TEMP") {
                paths.push(PathBuf::from(temp));
            }
            if let Ok(tmp) = std::env::var("TMP") {
                paths.push(PathBuf::from(tmp));
            }

            // Prefetch (Windows optimization files)
            paths.push(PathBuf::from("C:\\Windows\\Prefetch"));
        }

        #[cfg(unix)]
        {
            // Unix temp directories
            paths.push(PathBuf::from("/tmp"));
            paths.push(PathBuf::from("/var/tmp"));

            // User-specific temp
            if let Some(home) = dirs::home_dir() {
                paths.push(home.join(".cache/tmp"));
            }
        }

        // Application-specific temp directories
        if let Some(data_dir) = dirs::data_local_dir() {
            paths.push(data_dir.join("Temp"));
        }

        paths
    }

    /// Extensiones de archivos temporales conocidas
    fn is_temp_extension(&self, path: &Path) -> bool {
        if let Some(ext) = path.extension() {
            let ext_lower = ext.to_string_lossy().to_lowercase();
            matches!(
                ext_lower.as_str(),
                "tmp" | "temp" | "cache" | "bak" | "old" | "~" | "dmp" | "log"
            )
        } else {
            false
        }
    }

    /// Verifica si es un archivo temporal por nombre
    fn is_temp_filename(&self, path: &Path) -> bool {
        if let Some(filename) = path.file_name() {
            let name = filename.to_string_lossy().to_lowercase();

            // Archivos que empiezan con ~ son temporales
            if name.starts_with('~') {
                return true;
            }

            // Archivos temporales comunes
            let temp_patterns = vec![
                "thumbs.db",
                ".ds_store",
                "desktop.ini",
                "~$", // Office temp files
                ".tmp.",
                "_tmp_",
            ];

            temp_patterns.iter().any(|pattern| name.contains(pattern))
        } else {
            false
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

impl Default for TempFilesDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl CleanableDetector for TempFilesDetector {
    fn category(&self) -> CleanCategory {
        CleanCategory::TempFiles
    }

    async fn detect(&self, protection: &PathProtection) -> Result<Vec<CleanableFile>> {
        let mut cleanable = Vec::new();
        let temp_dirs = self.get_temp_directories();

        tracing::info!("Scanning {} temp directories", temp_dirs.len());

        for temp_dir in temp_dirs {
            if !temp_dir.exists() {
                continue;
            }

            tracing::debug!("Scanning temp directory: {:?}", temp_dir);

            let files = scan_directory(&temp_dir, protection, Some(5));

            for file_path in files {
                // Verificar si es temporal por extensión o nombre
                let is_temp =
                    self.is_temp_extension(&file_path) || self.is_temp_filename(&file_path);

                if !is_temp {
                    continue;
                }

                // Verificar edad
                if !self.is_old_enough(&file_path) {
                    continue;
                }

                let size = get_file_size(&file_path);
                let last_modified = get_last_modified(&file_path);
                let last_accessed = get_last_accessed(&file_path);

                let cleanable_file = CleanableFile {
                    path: file_path,
                    size,
                    category: CleanCategory::TempFiles,
                    reason: CleanReason::SystemTemp,
                    last_modified,
                    last_accessed,
                    metadata: None,
                };

                cleanable.push(cleanable_file);
            }
        }

        tracing::info!("Found {} cleanable temp files", cleanable.len());
        Ok(cleanable)
    }

    fn is_cleanable(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy().to_lowercase();

        // Verificar si está en un directorio temporal
        let temp_indicators = vec![
            "\\temp\\",
            "/tmp/",
            "/var/tmp/",
            "\\windows\\temp",
            "prefetch",
        ];

        let in_temp_dir = temp_indicators
            .iter()
            .any(|indicator| path_str.contains(indicator));

        // O si tiene extensión/nombre temporal
        in_temp_dir || self.is_temp_extension(path) || self.is_temp_filename(path)
    }

    fn description(&self) -> &str {
        "Temporary files from system and applications"
    }

    fn typical_savings_mb(&self) -> u64 {
        1000 // Typical temp files can be 1GB+
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_temp_extensions() {
        let detector = TempFilesDetector::new();

        assert!(detector.is_temp_extension(Path::new("file.tmp")));
        assert!(detector.is_temp_extension(Path::new("backup.bak")));
        assert!(detector.is_temp_extension(Path::new("crash.dmp")));
        assert!(!detector.is_temp_extension(Path::new("document.pdf")));
    }

    #[test]
    fn test_temp_filenames() {
        let detector = TempFilesDetector::new();

        assert!(detector.is_temp_filename(Path::new("~temp.txt")));
        assert!(detector.is_temp_filename(Path::new("Thumbs.db")));
        assert!(detector.is_temp_filename(Path::new(".DS_Store")));
        assert!(detector.is_temp_filename(Path::new("~$document.docx")));
        assert!(!detector.is_temp_filename(Path::new("important.txt")));
    }

    #[test]
    fn test_is_cleanable() {
        let detector = TempFilesDetector::new();

        #[cfg(target_os = "windows")]
        {
            assert!(detector.is_cleanable(Path::new("C:\\Windows\\Temp\\file.tmp")));
            assert!(detector.is_cleanable(Path::new(
                "C:\\Users\\Test\\AppData\\Local\\Temp\\cache.tmp"
            )));
        }

        #[cfg(unix)]
        {
            assert!(detector.is_cleanable(Path::new("/tmp/file.tmp")));
            assert!(detector.is_cleanable(Path::new("/var/tmp/cache.tmp")));
        }
    }
}
