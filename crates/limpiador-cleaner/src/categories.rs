/*!
# Categorías de limpieza

Define las categorías de archivos limpiables y sus metadatos.
*/

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Categorías de archivos limpiables
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CleanCategory {
    /// Caches de navegadores web
    BrowserCache,
    /// Cache de aplicaciones específicas (Spotify, Discord, VS Code, Steam, Adobe)
    AppCache,
    /// Archivos temporales del sistema y aplicaciones
    TempFiles,
    /// Miniaturas y thumbnails
    Thumbnails,
    /// Logs antiguos de aplicaciones
    OldLogs,
    /// Residuos de aplicaciones desinstaladas
    UninstallLeftovers,
    /// Descargas antiguas no utilizadas
    Downloads,
}

impl CleanCategory {
    /// Retorna todas las categorías disponibles
    pub fn all() -> Vec<Self> {
        vec![
            Self::BrowserCache,
            Self::AppCache,
            Self::TempFiles,
            Self::Thumbnails,
            Self::OldLogs,
            Self::UninstallLeftovers,
            Self::Downloads,
        ]
    }

    /// Nombre legible de la categoría
    pub fn name(&self) -> &'static str {
        match self {
            Self::BrowserCache => "Browser Cache",
            Self::AppCache => "Application Cache",
            Self::TempFiles => "Temporary Files",
            Self::Thumbnails => "Thumbnails",
            Self::OldLogs => "Old Logs",
            Self::UninstallLeftovers => "Uninstall Leftovers",
            Self::Downloads => "Old Downloads",
        }
    }

    /// Descripción de la categoría
    pub fn description(&self) -> &'static str {
        match self {
            Self::BrowserCache => {
                "Cached data from web browsers (Chrome, Firefox, Edge, Safari, Brave)"
            }
            Self::AppCache => {
                "Cached data from popular applications (Spotify, Discord, VS Code, Steam, Epic Games, Adobe)"
            }
            Self::TempFiles => "Temporary files from system and applications",
            Self::Thumbnails => "Image thumbnails cache (Windows, macOS, Linux)",
            Self::OldLogs => "Old log files from applications and system",
            Self::UninstallLeftovers => "Files left behind after uninstalling applications",
            Self::Downloads => "Files downloaded but never opened or used",
        }
    }

    /// Nivel de seguridad de limpiar esta categoría (0-10, mayor = más seguro)
    pub fn safety_level(&self) -> u8 {
        match self {
            Self::BrowserCache => 10,      // Muy seguro, regenerable
            Self::AppCache => 10,          // Muy seguro, regenerable
            Self::TempFiles => 9,          // Muy seguro, temporales por diseño
            Self::Thumbnails => 10,        // Totalmente seguro, regenerable
            Self::OldLogs => 8,            // Seguro, pero pueden contener debug info
            Self::UninstallLeftovers => 7, // Seguro, pero requiere detección inteligente
            Self::Downloads => 6,          // Requiere confirmación, pueden ser importantes
        }
    }

    /// Espacio típico que suele liberar en MB
    pub fn typical_savings_mb(&self) -> u64 {
        match self {
            Self::BrowserCache => 500,
            Self::AppCache => 2000, // Apps como Spotify/Discord pueden tener mucho cache
            Self::TempFiles => 1000,
            Self::Thumbnails => 200,
            Self::OldLogs => 100,
            Self::UninstallLeftovers => 300,
            Self::Downloads => 2000,
        }
    }
}

/// Razón por la cual un archivo es considerado limpiable
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CleanReason {
    /// Es un archivo de cache temporal
    TemporaryCache { app_name: String },
    /// Cache de aplicación específica (Spotify, Discord, etc.)
    AppCache(String),
    /// Archivo temporal del sistema
    SystemTemp,
    /// Log antiguo
    OldLog { age_days: u32 },
    /// Thumbnail regenerable
    ThumbnailCache,
    /// Residuo de aplicación desinstalada
    UninstallResidue { app_name: String },
    /// Descarga antigua nunca abierta
    UnusedDownload { age_days: u32, never_opened: bool },
    /// Archivo duplicado de cache
    DuplicateCache,
}

impl CleanReason {
    /// Retorna una explicación legible para el usuario
    pub fn explain(&self) -> String {
        match self {
            Self::TemporaryCache { app_name } => {
                format!(
                    "Temporary cache file from {}. Safe to delete, will be regenerated if needed.",
                    app_name
                )
            }
            Self::AppCache(app_info) => {
                format!(
                    "Application cache: {}. Safe to delete, will be regenerated when app is used.",
                    app_info
                )
            }
            Self::SystemTemp => "System temporary file. Safe to delete.".to_string(),
            Self::OldLog { age_days } => {
                format!("Log file {} days old. Can be safely removed.", age_days)
            }
            Self::ThumbnailCache => {
                "Thumbnail cache file. Safe to delete, will be regenerated when needed.".to_string()
            }
            Self::UninstallResidue { app_name } => {
                format!(
                    "Leftover file from uninstalled application '{}'. Safe to remove.",
                    app_name
                )
            }
            Self::UnusedDownload {
                age_days,
                never_opened,
            } => {
                if *never_opened {
                    format!("Downloaded {} days ago and never opened.", age_days)
                } else {
                    format!("Downloaded {} days ago.", age_days)
                }
            }
            Self::DuplicateCache => "Duplicate cache entry. Safe to remove.".to_string(),
        }
    }

    /// Nivel de confianza de que es seguro eliminar (0-100)
    pub fn confidence(&self) -> u8 {
        match self {
            Self::TemporaryCache { .. } => 95,
            Self::AppCache(..) => 100, // Muy seguro, apps regeneran su cache
            Self::SystemTemp => 98,
            Self::OldLog { age_days } => {
                if *age_days > 90 {
                    90
                } else if *age_days > 30 {
                    80
                } else {
                    70
                }
            }
            Self::ThumbnailCache => 100,
            Self::UninstallResidue { .. } => 85,
            Self::UnusedDownload {
                age_days,
                never_opened,
            } => {
                if *never_opened && *age_days > 180 {
                    80
                } else if *never_opened && *age_days > 90 {
                    70
                } else {
                    50
                }
            }
            Self::DuplicateCache => 95,
        }
    }
}

/// Archivo identificado como limpiable
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanableFile {
    /// Path del archivo
    pub path: PathBuf,
    /// Tamaño en bytes
    pub size: u64,
    /// Categoría a la que pertenece
    pub category: CleanCategory,
    /// Razón por la que es limpiable
    pub reason: CleanReason,
    /// Última vez modificado (timestamp Unix)
    pub last_modified: i64,
    /// Última vez accedido (timestamp Unix, si disponible)
    pub last_accessed: Option<i64>,
    /// Metadata adicional específica de la categoría
    pub metadata: Option<String>,
}

impl CleanableFile {
    /// Crea un nuevo archivo limpiable
    pub fn new(
        path: PathBuf,
        size: u64,
        category: CleanCategory,
        reason: CleanReason,
        last_modified: i64,
    ) -> Self {
        Self {
            path,
            size,
            category,
            reason,
            last_modified,
            last_accessed: None,
            metadata: None,
        }
    }

    /// Edad del archivo en días desde última modificación
    pub fn age_days(&self) -> u32 {
        let now = chrono::Utc::now().timestamp();
        let diff = now - self.last_modified;
        (diff / 86400).max(0) as u32
    }

    /// Retorna una descripción completa del archivo
    pub fn describe(&self) -> String {
        format!(
            "{} - {} - {}",
            self.path.display(),
            human_bytes(self.size),
            self.reason.explain()
        )
    }

    /// Prioridad de limpieza (mayor = más prioritario)
    pub fn priority(&self) -> u8 {
        let base_priority = match self.category {
            CleanCategory::BrowserCache => 80,
            CleanCategory::AppCache => 82,
            CleanCategory::TempFiles => 90,
            CleanCategory::Thumbnails => 85,
            CleanCategory::OldLogs => 70,
            CleanCategory::UninstallLeftovers => 75,
            CleanCategory::Downloads => 50,
        };

        // Ajustar por edad
        let age_bonus = (self.age_days() / 30).min(20) as u8;

        // Ajustar por tamaño (archivos grandes tienen más prioridad)
        let size_bonus = if self.size > 100_000_000 {
            10
        } else if self.size > 10_000_000 {
            5
        } else {
            0
        };

        (base_priority + age_bonus + size_bonus).min(100)
    }
}

/// Convierte bytes a formato legible
fn human_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;

    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }

    if unit_idx == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.2} {}", size, UNITS[unit_idx])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_all_categories() {
        let categories = CleanCategory::all();
        assert_eq!(categories.len(), 7);
        assert!(categories.contains(&CleanCategory::AppCache));
    }

    #[test]
    fn test_category_safety_levels() {
        assert_eq!(CleanCategory::BrowserCache.safety_level(), 10);
        assert_eq!(CleanCategory::AppCache.safety_level(), 10);
        assert_eq!(CleanCategory::TempFiles.safety_level(), 9);
        assert!(CleanCategory::Downloads.safety_level() >= 6);
    }

    #[test]
    fn test_clean_reason_confidence() {
        let reason = CleanReason::ThumbnailCache;
        assert_eq!(reason.confidence(), 100);

        let old_log = CleanReason::OldLog { age_days: 100 };
        assert!(old_log.confidence() >= 80);
    }

    #[test]
    fn test_cleanable_file_age() {
        let now = chrono::Utc::now().timestamp();
        let thirty_days_ago = now - (30 * 86400);

        let file = CleanableFile::new(
            PathBuf::from("/tmp/test.txt"),
            1024,
            CleanCategory::TempFiles,
            CleanReason::SystemTemp,
            thirty_days_ago,
        );

        assert_eq!(file.age_days(), 30);
    }

    #[test]
    fn test_human_bytes() {
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(1024), "1.00 KB");
        assert_eq!(human_bytes(1024 * 1024), "1.00 MB");
        assert_eq!(human_bytes(1024 * 1024 * 1024), "1.00 GB");
    }

    #[test]
    fn test_priority_calculation() {
        let file1 = CleanableFile::new(
            PathBuf::from("/tmp/test.txt"),
            1024,
            CleanCategory::TempFiles,
            CleanReason::SystemTemp,
            chrono::Utc::now().timestamp(),
        );

        let file2 = CleanableFile::new(
            PathBuf::from("/tmp/old.log"),
            200_000_000, // 200 MB
            CleanCategory::OldLogs,
            CleanReason::OldLog { age_days: 100 },
            chrono::Utc::now().timestamp() - (100 * 86400),
        );

        // Archivo grande y antiguo debería tener más prioridad
        assert!(file2.priority() > file1.priority());
    }
}
