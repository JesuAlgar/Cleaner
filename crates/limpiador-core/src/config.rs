/*!
# Configuration

Sistema de configuración de la aplicación.
Prioriza privacidad y transparencia.
*/

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Configuración principal de Limpiador
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub privacy: PrivacySettings,
    pub performance: PerformanceSettings,
    pub scanning: ScanningSettings,
    pub compression: CompressionSettings,
    pub quarantine: QuarantineSettings,
    pub protected_paths: Vec<PathBuf>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            privacy: PrivacySettings::default(),
            performance: PerformanceSettings::default(),
            scanning: ScanningSettings::default(),
            compression: CompressionSettings::default(),
            quarantine: QuarantineSettings::default(),
            protected_paths: Self::default_protected_paths(),
        }
    }
}

impl Config {
    /// Rutas protegidas por defecto según el OS
    fn default_protected_paths() -> Vec<PathBuf> {
        #[cfg(windows)]
        {
            vec![
                PathBuf::from("C:\\Windows"),
                PathBuf::from("C:\\Program Files"),
                PathBuf::from("C:\\Program Files (x86)"),
            ]
        }
        #[cfg(target_os = "macos")]
        {
            vec![
                PathBuf::from("/System"),
                PathBuf::from("/Library"),
                PathBuf::from("/Applications"),
                PathBuf::from("/usr"),
                PathBuf::from("/bin"),
                PathBuf::from("/sbin"),
            ]
        }
        #[cfg(target_os = "linux")]
        {
            vec![
                PathBuf::from("/sys"),
                PathBuf::from("/proc"),
                PathBuf::from("/dev"),
                PathBuf::from("/usr"),
                PathBuf::from("/bin"),
                PathBuf::from("/sbin"),
                PathBuf::from("/lib"),
                PathBuf::from("/lib64"),
            ]
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            vec![]
        }
    }
}

/// Configuración de privacidad (NO NEGOCIABLE)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivacySettings {
    /// Sin telemetría (siempre false)
    pub telemetry_enabled: bool,
    /// Generar logs locales
    pub enable_logging: bool,
    /// Directorio de logs (None = no logs)
    pub log_directory: Option<PathBuf>,
    /// Nivel de logging
    pub log_level: LogLevel,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            telemetry_enabled: false, // NUNCA true
            enable_logging: true,
            log_directory: Some(PathBuf::from("./logs")),
            log_level: LogLevel::Info,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

/// Configuración de rendimiento
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerformanceSettings {
    /// Número de threads para IO (None = auto)
    pub io_threads: Option<usize>,
    /// Número de threads para CPU (None = auto)
    pub cpu_threads: Option<usize>,
    /// Usar SIMD cuando esté disponible
    pub enable_simd: bool,
    /// Tamaño de buffer para lectura (bytes)
    pub read_buffer_size: usize,
    /// Usar memory mapping para archivos grandes
    pub use_mmap: bool,
    /// Umbral para mmap (bytes)
    pub mmap_threshold: u64,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            io_threads: None,
            cpu_threads: None,
            enable_simd: true,
            read_buffer_size: 8 * 1024 * 1024, // 8 MB
            use_mmap: true,
            mmap_threshold: 100 * 1024 * 1024, // 100 MB
        }
    }
}

/// Configuración de escaneo
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanningSettings {
    /// Seguir symlinks
    pub follow_symlinks: bool,
    /// Escaneo incremental (usar watchers)
    pub incremental_scan: bool,
    /// Calcular hash parcial por defecto
    pub compute_partial_hash: bool,
    /// Tamaño del hash parcial (KB desde inicio y fin)
    pub partial_hash_size_kb: usize,
    /// Calcular hash completo automáticamente
    pub compute_full_hash: bool,
    /// Solo para candidatos a duplicados
    pub full_hash_only_candidates: bool,
}

impl Default for ScanningSettings {
    fn default() -> Self {
        Self {
            follow_symlinks: false,
            incremental_scan: true,
            compute_partial_hash: true,
            partial_hash_size_kb: 64, // 64 KB
            compute_full_hash: false,
            full_hash_only_candidates: true,
        }
    }
}

/// Configuración de compresión
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionSettings {
    /// Formato por defecto
    pub default_format: CompressionFormat,
    /// Nivel de compresión (1-22 para zstd, 1-9 para otros)
    pub compression_level: i32,
    /// Ratio mínimo para comprimir (1.0 = no comprime si no ahorra)
    pub min_ratio: f32,
    /// Verificar checksum después de comprimir
    pub verify_after_compress: bool,
}

impl Default for CompressionSettings {
    fn default() -> Self {
        Self {
            default_format: CompressionFormat::Zstd,
            compression_level: 3,
            min_ratio: 1.05, // 5% de ahorro mínimo
            verify_after_compress: true,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum CompressionFormat {
    Zstd,
    Lz4,
    Brotli,
    Lzma2,
}

/// Configuración de cuarentena
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuarantineSettings {
    /// Directorio de cuarentena
    pub quarantine_directory: PathBuf,
    /// Días antes de auto-purgar (0 = nunca)
    pub auto_purge_days: u32,
    /// Verificar integridad al restaurar
    pub verify_on_restore: bool,
}

impl Default for QuarantineSettings {
    fn default() -> Self {
        Self {
            quarantine_directory: PathBuf::from("./.limpiador/quarantine"),
            auto_purge_days: 30,
            verify_on_restore: true,
        }
    }
}
