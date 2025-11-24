/*!
# Limpiador Cleaner

Limpieza inteligente de archivos basura sin romper el sistema.

## Características

- **Detección inteligente**: Reglas curadas manualmente para cada categoría
- **Seguridad extrema**: Múltiples capas de protección
- **Reversibilidad**: Integración con sistema de cuarentena
- **Transparencia**: Explicación detallada de cada archivo detectado

## Categorías soportadas

- **Browser Caches**: Chrome, Firefox, Edge, Safari, Brave
- **Temp Files**: Sistema, usuario, aplicaciones
- **Thumbnails**: Windows, macOS, Linux
- **Old Logs**: Aplicaciones, sistema, crashes
- **Uninstall Leftovers**: Residuos de desinstalación
- **Downloads**: Descargas antiguas no abiertas

## Uso

```rust
use limpiador_cleaner::{CleanerEngine, CleanCategory, CleanOptions};

let engine = CleanerEngine::new();
let options = CleanOptions {
    categories: vec![CleanCategory::BrowserCache],
    dry_run: true,
    min_age_days: 30,
    ..Default::default()
};

let cleanable = engine.find_cleanable(&options).await?;
let report = engine.clean(cleanable, &options).await?;
```
*/

pub mod categories;
pub mod detectors;
pub mod engine;
pub mod protection;
pub mod report;

pub use categories::{CleanCategory, CleanReason, CleanableFile};
pub use detectors::{
    AppCacheDetector, BrowserCacheDetector, DownloadsDetector, OldLogsDetector, TempFilesDetector,
    ThumbnailsDetector, UninstallLeftoversDetector,
};
pub use engine::{CleanOptions, CleanerEngine};
pub use protection::{PathProtection, ProtectedPaths};
pub use report::{CleanReport, CleanReportBuilder, CleanStats};

use limpiador_core::Result;
use std::path::Path;

/// Trait principal para detectores de archivos limpiables
#[async_trait::async_trait]
pub trait CleanableDetector: Send + Sync {
    /// Retorna la categoría que maneja este detector
    fn category(&self) -> CleanCategory;

    /// Detecta archivos limpiables en el sistema
    async fn detect(&self, protection: &PathProtection) -> Result<Vec<CleanableFile>>;

    /// Verifica si un path específico es limpiable
    fn is_cleanable(&self, path: &Path) -> bool;

    /// Descripción de lo que limpia este detector
    fn description(&self) -> &str;

    /// Estimación de espacio que típicamente libera (en MB)
    fn typical_savings_mb(&self) -> u64 {
        0
    }
}

/// Trait para limpiadores con capacidad de eliminar archivos
#[async_trait::async_trait]
pub trait Cleaner: Send + Sync {
    /// Encuentra archivos a limpiar
    async fn find_cleanable(&self, options: &CleanOptions) -> Result<Vec<CleanableFile>>;

    /// Limpia archivos (respeta dry_run)
    async fn clean(&self, files: Vec<CleanableFile>, options: &CleanOptions)
        -> Result<CleanReport>;

    /// Estima cuánto espacio se puede liberar
    async fn estimate_savings(&self, options: &CleanOptions) -> Result<u64>;
}
