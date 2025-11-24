/*!
# Limpiador Core

Este módulo contiene los tipos fundamentales, traits y utilidades compartidas
por todos los componentes de Limpiador.

## Responsabilidades

- **Tipos de datos comunes**: FileEntry, FileMetadata, HashDigest, etc.
- **Traits fundamentales**: Analyzer, Cleaner, Compressor, etc.
- **Gestión de errores**: Error types unificados
- **Configuración**: Settings y opciones de privacidad
- **Métricas**: Estructuras para reportar progreso y resultados

## Principios

- Privacidad absoluta: sin telemetría
- Tipos con validación en compile-time cuando sea posible
- Zero-cost abstractions
*/

pub mod config;
pub mod error;
pub mod metrics;
pub mod types;
pub mod utils;

// Re-exports principales
pub use config::{Config, PerformanceSettings, PrivacySettings};
pub use error::{Error, Result};
pub use metrics::{CleanMetrics, CompressionMetrics, ScanMetrics};
pub use types::{
    FileEntry, FileId, FileMetadata, FilePath, FileSize, FileType, HashDigest, Timestamp,
};
