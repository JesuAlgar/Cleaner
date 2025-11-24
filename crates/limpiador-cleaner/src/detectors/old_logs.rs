/*!
# Old Logs Detector

Detecta y limpia archivos de log antiguos.
*/

use crate::detectors::{get_file_size, get_last_accessed, get_last_modified, scan_directory};
use crate::protection::PathProtection;
use crate::{CleanCategory, CleanReason, CleanableDetector, CleanableFile};
use limpiador_core::Result;
use std::path::{Path, PathBuf};

pub struct OldLogsDetector {
    min_age_days: u32,
}

impl OldLogsDetector {
    pub fn new() -> Self {
        Self {
            min_age_days: 30, // Logs de más de 30 días
        }
    }

    pub fn with_min_age(mut self, days: u32) -> Self {
        self.min_age_days = days;
        self
    }

    fn get_log_directories(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            paths.push(PathBuf::from("C:\\Windows\\Logs"));

            if let Some(data_dir) = dirs::data_local_dir() {
                paths.push(data_dir.join("Logs"));
            }

            if let Some(home) = dirs::home_dir() {
                paths.push(home.join("AppData\\Local\\CrashDumps"));
            }
        }

        #[cfg(unix)]
        {
            paths.push(PathBuf::from("/var/log"));

            if let Some(home) = dirs::home_dir() {
                paths.push(home.join(".local/share/logs"));
                paths.push(home.join(".cache/logs"));
            }
        }

        paths
    }

    fn is_log_file(&self, path: &Path) -> bool {
        if let Some(ext) = path.extension() {
            let ext_lower = ext.to_string_lossy().to_lowercase();
            matches!(ext_lower.as_str(), "log" | "dmp" | "crash" | "trace")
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

impl Default for OldLogsDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl CleanableDetector for OldLogsDetector {
    fn category(&self) -> CleanCategory {
        CleanCategory::OldLogs
    }

    async fn detect(&self, protection: &PathProtection) -> Result<Vec<CleanableFile>> {
        let mut cleanable = Vec::new();
        let log_dirs = self.get_log_directories();

        tracing::info!("Scanning {} log directories", log_dirs.len());

        for log_dir in log_dirs {
            if !log_dir.exists() {
                continue;
            }

            let files = scan_directory(&log_dir, protection, Some(5));

            for file_path in files {
                if !self.is_log_file(&file_path) || !self.is_old_enough(&file_path) {
                    continue;
                }

                let size = get_file_size(&file_path);
                let last_modified = get_last_modified(&file_path);
                let last_accessed = get_last_accessed(&file_path);
                let age_days = ((chrono::Utc::now().timestamp() - last_modified) / 86400) as u32;

                let cleanable_file = CleanableFile {
                    path: file_path,
                    size,
                    category: CleanCategory::OldLogs,
                    reason: CleanReason::OldLog { age_days },
                    last_modified,
                    last_accessed,
                    metadata: None,
                };

                cleanable.push(cleanable_file);
            }
        }

        tracing::info!("Found {} cleanable log files", cleanable.len());
        Ok(cleanable)
    }

    fn is_cleanable(&self, path: &Path) -> bool {
        self.is_log_file(path)
    }

    fn description(&self) -> &str {
        "Old log files and crash dumps"
    }

    fn typical_savings_mb(&self) -> u64 {
        100
    }
}
