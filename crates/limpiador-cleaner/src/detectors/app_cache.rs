/*!
# Application-Specific Cache Detector

Detecta y limpia cache de aplicaciones populares:
- Spotify
- Discord
- VS Code
- Steam / Epic Games
- Adobe Applications
*/

use crate::detectors::{get_last_accessed, get_last_modified};
use crate::{CleanCategory, CleanReason, CleanableDetector, CleanableFile, PathProtection};
use limpiador_core::Result;
use std::path::{Path, PathBuf};
use tracing::info;

/// Detector de cache de aplicaciones específicas
pub struct AppCacheDetector;

impl AppCacheDetector {
    pub fn new() -> Self {
        Self
    }

    /// Obtiene las rutas de cache de Spotify
    fn get_spotify_cache_paths(&self) -> Vec<(String, PathBuf)> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            if let Ok(appdata) = std::env::var("APPDATA") {
                let spotify_base = PathBuf::from(&appdata).join("Spotify");

                paths.push(("Spotify Cache".to_string(), spotify_base.join("Storage")));
                paths.push(("Spotify Data".to_string(), spotify_base.join("Data")));
                paths.push((
                    "Spotify Browser Cache".to_string(),
                    spotify_base.join("Browser"),
                ));
            }

            if let Ok(localappdata) = std::env::var("LOCALAPPDATA") {
                paths.push((
                    "Spotify Temp".to_string(),
                    PathBuf::from(&localappdata).join("Spotify").join("Storage"),
                ));
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(home) = dirs::home_dir() {
                let spotify_base = home
                    .join("Library")
                    .join("Application Support")
                    .join("Spotify");

                paths.push((
                    "Spotify Cache".to_string(),
                    spotify_base.join("PersistentCache"),
                ));
                paths.push(("Spotify Data".to_string(), spotify_base.join("Data")));
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(home) = dirs::home_dir() {
                paths.push((
                    "Spotify Cache".to_string(),
                    home.join(".cache").join("spotify"),
                ));
            }
        }

        paths
    }

    /// Obtiene las rutas de cache de Discord
    fn get_discord_cache_paths(&self) -> Vec<(String, PathBuf)> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            if let Ok(appdata) = std::env::var("APPDATA") {
                let discord_base = PathBuf::from(&appdata).join("discord");

                paths.push(("Discord Cache".to_string(), discord_base.join("Cache")));
                paths.push((
                    "Discord Code Cache".to_string(),
                    discord_base.join("Code Cache"),
                ));
                paths.push((
                    "Discord GPU Cache".to_string(),
                    discord_base.join("GPUCache"),
                ));
                paths.push(("Discord Logs".to_string(), discord_base.join("logs")));
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(home) = dirs::home_dir() {
                let discord_base = home
                    .join("Library")
                    .join("Application Support")
                    .join("discord");

                paths.push(("Discord Cache".to_string(), discord_base.join("Cache")));
                paths.push((
                    "Discord Code Cache".to_string(),
                    discord_base.join("Code Cache"),
                ));
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(home) = dirs::home_dir() {
                let discord_base = home.join(".config").join("discord");

                paths.push(("Discord Cache".to_string(), discord_base.join("Cache")));
                paths.push((
                    "Discord Code Cache".to_string(),
                    discord_base.join("Code Cache"),
                ));
            }
        }

        paths
    }

    /// Obtiene las rutas de cache de VS Code
    fn get_vscode_cache_paths(&self) -> Vec<(String, PathBuf)> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            if let Ok(appdata) = std::env::var("APPDATA") {
                let vscode_base = PathBuf::from(&appdata).join("Code");

                paths.push(("VS Code Cache".to_string(), vscode_base.join("Cache")));
                paths.push((
                    "VS Code CachedData".to_string(),
                    vscode_base.join("CachedData"),
                ));
                paths.push((
                    "VS Code Code Cache".to_string(),
                    vscode_base.join("Code Cache"),
                ));
                paths.push(("VS Code Logs".to_string(), vscode_base.join("logs")));
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(home) = dirs::home_dir() {
                let vscode_base = home
                    .join("Library")
                    .join("Application Support")
                    .join("Code");

                paths.push(("VS Code Cache".to_string(), vscode_base.join("Cache")));
                paths.push((
                    "VS Code CachedData".to_string(),
                    vscode_base.join("CachedData"),
                ));
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(home) = dirs::home_dir() {
                let vscode_base = home.join(".config").join("Code");

                paths.push(("VS Code Cache".to_string(), vscode_base.join("Cache")));
                paths.push((
                    "VS Code CachedData".to_string(),
                    vscode_base.join("CachedData"),
                ));
            }
        }

        paths
    }

    /// Obtiene las rutas de cache de Steam
    fn get_steam_cache_paths(&self) -> Vec<(String, PathBuf)> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            // Steam en Program Files
            if let Ok(program_files) = std::env::var("ProgramFiles(x86)") {
                let steam_base = PathBuf::from(&program_files).join("Steam");

                paths.push((
                    "Steam HTML Cache".to_string(),
                    steam_base.join("appcache").join("httpcache"),
                ));
                paths.push((
                    "Steam Shader Cache".to_string(),
                    steam_base.join("steamapps").join("shadercache"),
                ));
                paths.push(("Steam Logs".to_string(), steam_base.join("logs")));
            }

            // Steam en usuario
            if let Ok(localappdata) = std::env::var("LOCALAPPDATA") {
                paths.push((
                    "Steam Browser Cache".to_string(),
                    PathBuf::from(&localappdata).join("Steam").join("htmlcache"),
                ));
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(home) = dirs::home_dir() {
                let steam_base = home
                    .join("Library")
                    .join("Application Support")
                    .join("Steam");

                paths.push((
                    "Steam HTML Cache".to_string(),
                    steam_base.join("appcache").join("httpcache"),
                ));
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Some(home) = dirs::home_dir() {
                let steam_base = home.join(".steam").join("steam");

                paths.push((
                    "Steam HTML Cache".to_string(),
                    steam_base.join("appcache").join("httpcache"),
                ));
                paths.push((
                    "Steam Shader Cache".to_string(),
                    steam_base.join("steamapps").join("shadercache"),
                ));
            }
        }

        paths
    }

    /// Obtiene las rutas de cache de Epic Games Launcher
    fn get_epic_cache_paths(&self) -> Vec<(String, PathBuf)> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            if let Ok(localappdata) = std::env::var("LOCALAPPDATA") {
                let epic_base = PathBuf::from(&localappdata)
                    .join("EpicGamesLauncher")
                    .join("Saved");

                paths.push(("Epic Games Cache".to_string(), epic_base.join("webcache")));
                paths.push(("Epic Games Logs".to_string(), epic_base.join("Logs")));
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(home) = dirs::home_dir() {
                let epic_base = home
                    .join("Library")
                    .join("Application Support")
                    .join("Epic");

                paths.push(("Epic Games Cache".to_string(), epic_base.join("webcache")));
            }
        }

        paths
    }

    /// Obtiene las rutas de cache de Adobe Applications
    fn get_adobe_cache_paths(&self) -> Vec<(String, PathBuf)> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            if let Ok(appdata) = std::env::var("APPDATA") {
                let adobe_base = PathBuf::from(&appdata).join("Adobe");

                // Adobe Common
                paths.push((
                    "Adobe Common Cache".to_string(),
                    adobe_base.join("Common").join("Media Cache Files"),
                ));

                // Photoshop
                paths.push((
                    "Photoshop Temp".to_string(),
                    adobe_base.join("Adobe Photoshop").join("Temp"),
                ));

                // Premiere Pro
                paths.push((
                    "Premiere Pro Media Cache".to_string(),
                    adobe_base.join("Common").join("Media Cache"),
                ));

                // After Effects
                paths.push((
                    "After Effects Disk Cache".to_string(),
                    adobe_base.join("Common").join("Disk Cache"),
                ));
            }

            if let Ok(localappdata) = std::env::var("LOCALAPPDATA") {
                paths.push((
                    "Adobe Crash Reports".to_string(),
                    PathBuf::from(&localappdata).join("Adobe").join("CRLogs"),
                ));
            }
        }

        #[cfg(target_os = "macos")]
        {
            if let Some(home) = dirs::home_dir() {
                let adobe_base = home
                    .join("Library")
                    .join("Application Support")
                    .join("Adobe");

                paths.push((
                    "Adobe Common Cache".to_string(),
                    adobe_base.join("Common").join("Media Cache Files"),
                ));
                paths.push((
                    "Adobe Media Cache".to_string(),
                    adobe_base.join("Common").join("Media Cache"),
                ));
            }
        }

        paths
    }

    /// Recopila todos los archivos de cache de aplicaciones
    fn collect_app_cache_files(&self, protection: &PathProtection) -> Vec<CleanableFile> {
        let mut cleanable = Vec::new();

        let sources = vec![
            self.get_spotify_cache_paths(),
            self.get_discord_cache_paths(),
            self.get_vscode_cache_paths(),
            self.get_steam_cache_paths(),
            self.get_epic_cache_paths(),
            self.get_adobe_cache_paths(),
        ];

        for entries in sources {
            for (label, path) in entries {
                if !path.exists() || !protection.is_safe_to_clean(&path) {
                    continue;
                }

                if let Ok(dir_entries) = std::fs::read_dir(&path) {
                    for entry in dir_entries.flatten() {
                        let Ok(metadata) = entry.metadata() else {
                            continue;
                        };
                        if !metadata.is_file() {
                            continue;
                        }

                        let entry_path = entry.path();
                        if !protection.is_safe_to_clean(entry_path.as_path()) {
                            continue;
                        }

                        let last_modified = get_last_modified(entry_path.as_path());
                        let last_accessed = get_last_accessed(entry_path.as_path());

                        cleanable.push(CleanableFile {
                            path: entry_path,
                            size: metadata.len(),
                            category: CleanCategory::AppCache,
                            reason: CleanReason::AppCache(label.clone()),
                            last_modified,
                            last_accessed,
                            metadata: Some(format!("Origen: {}", label)),
                        });
                    }
                }
            }
        }

        info!(
            "Encontrados {} archivos de cache de aplicaciones",
            cleanable.len()
        );
        cleanable
    }
}

#[async_trait::async_trait]
impl CleanableDetector for AppCacheDetector {
    fn category(&self) -> CleanCategory {
        CleanCategory::AppCache
    }

    async fn detect(&self, protection: &PathProtection) -> Result<Vec<CleanableFile>> {
        Ok(self.collect_app_cache_files(protection))
    }

    fn is_cleanable(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy().to_lowercase();
        let indicators = ["spotify", "discord", "vscode", "steam", "epic", "adobe"];

        indicators
            .iter()
            .any(|indicator| path_str.contains(indicator) && path_str.contains("cache"))
    }

    fn description(&self) -> &str {
        "Caches generadas por aplicaciones populares (Spotify, Discord, VS Code, Steam, Epic, Adobe)"
    }

    fn typical_savings_mb(&self) -> u64 {
        1500
    }
}

impl Default for AppCacheDetector {
    fn default() -> Self {
        Self::new()
    }
}
