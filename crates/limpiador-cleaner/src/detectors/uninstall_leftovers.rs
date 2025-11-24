/*!
# Uninstall Leftovers Detector

Detecta residuos de aplicaciones desinstaladas.
*/

use crate::detectors::get_last_accessed;
use crate::protection::PathProtection;
use crate::{CleanCategory, CleanReason, CleanableDetector, CleanableFile};
use limpiador_core::Result;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub struct UninstallLeftoversDetector {
    known_installers: HashSet<String>,
}

impl UninstallLeftoversDetector {
    pub fn new() -> Self {
        let mut known_installers = HashSet::new();

        // Instaladores conocidos que dejan archivos temporales
        known_installers.insert("Setup".to_string());
        known_installers.insert("Installer".to_string());
        known_installers.insert("Install".to_string());
        known_installers.insert("Uninstall".to_string());

        Self { known_installers }
    }

    fn get_potential_leftover_directories(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();

        #[cfg(target_os = "windows")]
        {
            if let Some(data_dir) = dirs::data_local_dir() {
                // Directorios comunes de residuos
                paths.push(data_dir.clone());
            }

            if let Some(home) = dirs::home_dir() {
                paths.push(home.join("AppData\\Roaming"));
            }
        }

        #[cfg(unix)]
        {
            if let Some(home) = dirs::home_dir() {
                paths.push(home.join(".local/share"));
                paths.push(home.join(".config"));
            }
        }

        paths
    }

    fn looks_like_leftover(&self, path: &Path) -> bool {
        // Heurística simple: directorios vacíos o con pocos archivos
        // que contienen nombres de instaladores conocidos

        if !path.is_dir() {
            return false;
        }

        if let Some(name) = path.file_name() {
            let name_str = name.to_string_lossy().to_lowercase();

            // Buscar palabras clave de instaladores
            for installer in &self.known_installers {
                if name_str.contains(&installer.to_lowercase()) {
                    // Verificar si el directorio está mayormente vacío
                    if let Ok(entries) = std::fs::read_dir(path) {
                        let count = entries.count();
                        return count < 5; // Menos de 5 archivos = probablemente residuo
                    }
                }
            }
        }

        false
    }
}

impl Default for UninstallLeftoversDetector {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl CleanableDetector for UninstallLeftoversDetector {
    fn category(&self) -> CleanCategory {
        CleanCategory::UninstallLeftovers
    }

    async fn detect(&self, protection: &PathProtection) -> Result<Vec<CleanableFile>> {
        let mut cleanable = Vec::new();
        let search_dirs = self.get_potential_leftover_directories();

        tracing::info!(
            "Scanning for uninstall leftovers in {} directories",
            search_dirs.len()
        );

        for search_dir in search_dirs {
            if !search_dir.exists() {
                continue;
            }

            // Solo escanear un nivel
            if let Ok(entries) = std::fs::read_dir(&search_dir) {
                for entry in entries.filter_map(|e| e.ok()) {
                    let path = entry.path();

                    if !protection.is_safe_to_clean(&path) {
                        continue;
                    }

                    if self.looks_like_leftover(&path) {
                        if let Ok(metadata) = std::fs::metadata(&path) {
                            let size = metadata.len();
                            let last_modified = metadata
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0);

                            let app_name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .unwrap_or_else(|| "Unknown".to_string());

                            let cleanable_file = CleanableFile {
                                path: path.clone(),
                                size,
                                category: CleanCategory::UninstallLeftovers,
                                reason: CleanReason::UninstallResidue {
                                    app_name: app_name.clone(),
                                },
                                last_modified,
                                last_accessed: get_last_accessed(&path),
                                metadata: Some(format!("Leftover from: {}", app_name)),
                            };

                            cleanable.push(cleanable_file);
                        }
                    }
                }
            }
        }

        tracing::info!("Found {} potential uninstall leftovers", cleanable.len());
        Ok(cleanable)
    }

    fn is_cleanable(&self, path: &Path) -> bool {
        self.looks_like_leftover(path)
    }

    fn description(&self) -> &str {
        "Leftover files and folders from uninstalled applications"
    }

    fn typical_savings_mb(&self) -> u64 {
        300
    }
}
