/*!
# Browser Cache Detector

Detecta y limpia caches de navegadores web populares.
Soporta: Chrome, Firefox, Edge, Safari, Brave, Opera
*/

use crate::detectors::{get_file_size, get_last_accessed, get_last_modified, scan_directory};
use crate::protection::PathProtection;
use crate::{CleanCategory, CleanReason, CleanableDetector, CleanableFile};
use limpiador_core::Result;
use std::path::{Path, PathBuf};

pub struct BrowserCacheDetector {
    /// Edad mínima en días para considerar limpiable
    min_age_days: u32,
}

impl BrowserCacheDetector {
    pub fn new() -> Self {
        Self {
            min_age_days: 7, // Por defecto, cache de más de 7 días
        }
    }

    pub fn with_min_age(mut self, days: u32) -> Self {
        self.min_age_days = days;
        self
    }

    /// Retorna las rutas de cache para cada navegador
    fn get_browser_cache_paths(&self) -> Vec<(String, PathBuf)> {
        let mut paths = Vec::new();

        if let Some(data_dir) = dirs::data_local_dir() {
            // Google Chrome
            #[cfg(target_os = "windows")]
            {
                paths.push((
                    "Chrome".to_string(),
                    data_dir.join("Google\\Chrome\\User Data\\Default\\Cache"),
                ));
                paths.push((
                    "Chrome".to_string(),
                    data_dir.join("Google\\Chrome\\User Data\\Default\\Code Cache"),
                ));
                paths.push((
                    "Chrome".to_string(),
                    data_dir.join("Google\\Chrome\\User Data\\Default\\GPUCache"),
                ));
            }

            #[cfg(target_os = "macos")]
            {
                if let Some(home) = dirs::home_dir() {
                    paths.push((
                        "Chrome".to_string(),
                        home.join("Library/Caches/Google/Chrome/Default"),
                    ));
                }
            }

            #[cfg(target_os = "linux")]
            {
                if let Some(cache) = dirs::cache_dir() {
                    paths.push((
                        "Chrome".to_string(),
                        cache.join("google-chrome/Default/Cache"),
                    ));
                    paths.push(("Chromium".to_string(), cache.join("chromium/Default/Cache")));
                }
            }

            // Microsoft Edge
            #[cfg(target_os = "windows")]
            {
                paths.push((
                    "Edge".to_string(),
                    data_dir.join("Microsoft\\Edge\\User Data\\Default\\Cache"),
                ));
                paths.push((
                    "Edge".to_string(),
                    data_dir.join("Microsoft\\Edge\\User Data\\Default\\Code Cache"),
                ));
            }

            // Brave
            #[cfg(target_os = "windows")]
            {
                paths.push((
                    "Brave".to_string(),
                    data_dir.join("BraveSoftware\\Brave-Browser\\User Data\\Default\\Cache"),
                ));
            }

            #[cfg(target_os = "macos")]
            {
                if let Some(home) = dirs::home_dir() {
                    paths.push((
                        "Brave".to_string(),
                        home.join("Library/Caches/BraveSoftware/Brave-Browser/Default"),
                    ));
                }
            }

            // Opera
            #[cfg(target_os = "windows")]
            {
                paths.push((
                    "Opera".to_string(),
                    data_dir.join("Opera Software\\Opera Stable\\Cache"),
                ));
            }
        }

        // Firefox (usa profile-based paths)
        self.add_firefox_cache_paths(&mut paths);

        // Safari (macOS only)
        #[cfg(target_os = "macos")]
        self.add_safari_cache_paths(&mut paths);

        paths
    }

    fn add_firefox_cache_paths(&self, paths: &mut Vec<(String, PathBuf)>) {
        #[cfg(target_os = "windows")]
        {
            if let Some(data_dir) = dirs::data_local_dir() {
                let firefox_dir = data_dir.join("Mozilla\\Firefox\\Profiles");
                if firefox_dir.exists() {
                    if let Ok(entries) = std::fs::read_dir(&firefox_dir) {
                        for entry in entries.filter_map(|e| e.ok()) {
                            let profile_path = entry.path();
                            if profile_path.is_dir() {
                                paths.push(("Firefox".to_string(), profile_path.join("cache2")));
                                paths.push((
                                    "Firefox".to_string(),
                                    profile_path.join("startupCache"),
                                ));
                            }
                        }
                    }
                }
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(home) = dirs::home_dir() {
                let firefox_dir = home.join("Library/Caches/Firefox/Profiles");
                if firefox_dir.exists() {
                    if let Ok(entries) = std::fs::read_dir(&firefox_dir) {
                        for entry in entries.filter_map(|e| e.ok()) {
                            paths.push(("Firefox".to_string(), entry.path()));
                        }
                    }
                }
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(cache) = dirs::cache_dir() {
                let firefox_dir = cache.join("mozilla/firefox");
                if firefox_dir.exists() {
                    if let Ok(entries) = std::fs::read_dir(&firefox_dir) {
                        for entry in entries.filter_map(|e| e.ok()) {
                            paths.push(("Firefox".to_string(), entry.path()));
                        }
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[allow(dead_code)]
    fn add_safari_cache_paths(&self, paths: &mut Vec<(String, PathBuf)>) {
        if let Some(home) = dirs::home_dir() {
            paths.push((
                "Safari".to_string(),
                home.join("Library/Caches/com.apple.Safari"),
            ));
            paths.push((
                "Safari".to_string(),
                home.join("Library/Caches/com.apple.WebKit.Networking"),
            ));
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn add_safari_cache_paths(&self, _paths: &mut Vec<(String, PathBuf)>) {
        // Safari only on macOS
    }

    /// Verifica si un archivo de cache es lo suficientemente antiguo
    fn is_old_enough(&self, path: &Path) -> bool {
        let now = chrono::Utc::now().timestamp();
        let last_modified = get_last_modified(path);
        let age_seconds = now - last_modified;
        let age_days = (age_seconds / 86400) as u32;

        age_days >= self.min_age_days
    }
}

impl Default for BrowserCacheDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl CleanableDetector for BrowserCacheDetector {
    fn category(&self) -> CleanCategory {
        CleanCategory::BrowserCache
    }

    async fn detect(&self, protection: &PathProtection) -> Result<Vec<CleanableFile>> {
        let mut cleanable = Vec::new();
        let cache_paths = self.get_browser_cache_paths();

        tracing::info!("Scanning {} browser cache locations", cache_paths.len());

        for (browser_name, cache_path) in cache_paths {
            if !cache_path.exists() {
                tracing::debug!("Cache path does not exist: {:?}", cache_path);
                continue;
            }

            tracing::debug!("Scanning {} cache at {:?}", browser_name, cache_path);

            // Escanear archivos en el directorio de cache
            let files = scan_directory(&cache_path, protection, Some(10));

            for file_path in files {
                // Verificar edad del archivo
                if !self.is_old_enough(&file_path) {
                    continue;
                }

                let size = get_file_size(&file_path);
                let last_modified = get_last_modified(&file_path);
                let last_accessed = get_last_accessed(&file_path);

                let cleanable_file = CleanableFile {
                    path: file_path,
                    size,
                    category: CleanCategory::BrowserCache,
                    reason: CleanReason::TemporaryCache {
                        app_name: browser_name.clone(),
                    },
                    last_modified,
                    last_accessed,
                    metadata: Some(format!("Browser: {}", browser_name)),
                };

                cleanable.push(cleanable_file);
            }
        }

        tracing::info!("Found {} cleanable browser cache files", cleanable.len());
        Ok(cleanable)
    }

    fn is_cleanable(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy().to_lowercase();

        // Verificar si está en un directorio de cache de navegador conocido
        let cache_indicators = vec![
            "chrome\\user data\\default\\cache",
            "firefox\\profiles\\",
            "edge\\user data\\default\\cache",
            "brave\\user data\\default\\cache",
            "opera\\cache",
            "safari\\cache",
            "cache2",
            "gpucache",
            "code cache",
        ];

        cache_indicators
            .iter()
            .any(|indicator| path_str.contains(indicator))
    }

    fn description(&self) -> &str {
        "Browser cache files from Chrome, Firefox, Edge, Safari, and Brave"
    }

    fn typical_savings_mb(&self) -> u64 {
        500 // Typical browser cache is around 500MB
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_detector_category() {
        let detector = BrowserCacheDetector::new();
        assert_eq!(detector.category(), CleanCategory::BrowserCache);
    }

    #[test]
    fn test_is_cleanable() {
        let detector = BrowserCacheDetector::new();

        #[cfg(target_os = "windows")]
        {
            assert!(detector.is_cleanable(Path::new("C:\\Users\\Test\\AppData\\Local\\Google\\Chrome\\User Data\\Default\\Cache\\file.tmp")));
            assert!(detector.is_cleanable(Path::new("C:\\Users\\Test\\AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache\\data.bin")));
        }

        assert!(!detector.is_cleanable(Path::new("/home/user/Documents/important.pdf")));
    }

    #[test]
    fn test_with_min_age() {
        let detector = BrowserCacheDetector::new().with_min_age(30);
        assert_eq!(detector.min_age_days, 30);
    }
}
