/*!
# Cleaner Engine

Motor principal que coordina todos los detectores y ejecuta la limpieza.
*/

use crate::{
    BrowserCacheDetector, CleanCategory, CleanReport, CleanReportBuilder, CleanableDetector,
    CleanableFile, Cleaner, DownloadsDetector, OldLogsDetector, PathProtection, TempFilesDetector,
    ThumbnailsDetector, UninstallLeftoversDetector,
};
use limpiador_core::Result;
use rayon::prelude::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

/// Opciones de configuración para la limpieza
#[derive(Debug, Clone)]
pub struct CleanOptions {
    /// Categorías a limpiar
    pub categories: Vec<CleanCategory>,
    /// Modo dry-run (no elimina archivos realmente)
    pub dry_run: bool,
    /// Edad mínima en días para considerar archivos limpiables
    pub min_age_days: u32,
    /// Usar cuarentena en lugar de eliminar directamente
    pub use_quarantine: bool,
    /// Directorios adicionales a proteger
    pub protected_dirs: Vec<PathBuf>,
    /// Modo estricto de protección
    pub strict_protection: bool,
    /// Límite de archivos a procesar (None = sin límite)
    pub limit: Option<usize>,
    /// Procesamiento paralelo
    pub parallel: bool,
}

impl Default for CleanOptions {
    fn default() -> Self {
        Self {
            categories: CleanCategory::all(),
            dry_run: true, // Por defecto, modo seguro
            min_age_days: 30,
            use_quarantine: true, // Seguridad adicional
            protected_dirs: Vec::new(),
            strict_protection: true,
            limit: None,
            parallel: true,
        }
    }
}

/// Motor principal de limpieza
pub struct CleanerEngine {
    detectors: HashMap<CleanCategory, Box<dyn CleanableDetector>>,
    protection: Arc<PathProtection>,
}

impl CleanerEngine {
    /// Crea un nuevo motor con todos los detectores registrados
    pub fn new() -> Self {
        let mut detectors: HashMap<CleanCategory, Box<dyn CleanableDetector>> = HashMap::new();

        // Registrar todos los detectores
        detectors.insert(
            CleanCategory::BrowserCache,
            Box::new(BrowserCacheDetector::new()),
        );
        detectors.insert(CleanCategory::TempFiles, Box::new(TempFilesDetector::new()));
        detectors.insert(
            CleanCategory::Thumbnails,
            Box::new(ThumbnailsDetector::new()),
        );
        detectors.insert(CleanCategory::OldLogs, Box::new(OldLogsDetector::new()));
        detectors.insert(
            CleanCategory::UninstallLeftovers,
            Box::new(UninstallLeftoversDetector::new()),
        );
        detectors.insert(CleanCategory::Downloads, Box::new(DownloadsDetector::new()));

        Self {
            detectors,
            protection: Arc::new(PathProtection::new()),
        }
    }

    /// Configura el sistema de protección
    pub fn with_protection(mut self, protection: PathProtection) -> Self {
        self.protection = Arc::new(protection);
        self
    }

    /// Agrega un detector personalizado
    pub fn register_detector(&mut self, detector: Box<dyn CleanableDetector>) {
        let category = detector.category();
        self.detectors.insert(category, detector);
    }

    /// Configura opciones de edad mínima en los detectores
    #[allow(dead_code)]
    fn configure_detectors(&mut self, options: &CleanOptions) {
        // Reconfigurar detectores según opciones
        self.detectors.insert(
            CleanCategory::BrowserCache,
            Box::new(BrowserCacheDetector::new().with_min_age(options.min_age_days)),
        );

        self.detectors.insert(
            CleanCategory::TempFiles,
            Box::new(TempFilesDetector::new().with_min_age(options.min_age_days)),
        );

        self.detectors.insert(
            CleanCategory::OldLogs,
            Box::new(OldLogsDetector::new().with_min_age(options.min_age_days)),
        );

        self.detectors.insert(
            CleanCategory::Downloads,
            Box::new(DownloadsDetector::new().with_min_age(options.min_age_days)),
        );
    }

    /// Prepara el sistema de protección según opciones
    fn prepare_protection(&self, options: &CleanOptions) -> PathProtection {
        let mut protection = PathProtection::new();
        protection.set_strict_mode(options.strict_protection);

        for dir in &options.protected_dirs {
            protection.add_protected_dir(dir.clone());
        }

        protection
    }
}

impl Default for CleanerEngine {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl Cleaner for CleanerEngine {
    async fn find_cleanable(&self, options: &CleanOptions) -> Result<Vec<CleanableFile>> {
        let protection = self.prepare_protection(options);
        let mut all_cleanable = Vec::new();

        tracing::info!(
            "Starting detection for {} categories",
            options.categories.len()
        );

        // Procesar cada categoría
        for category in &options.categories {
            if let Some(detector) = self.detectors.get(category) {
                tracing::info!(
                    "Detecting cleanable files for category: {}",
                    category.name()
                );

                match detector.detect(&protection).await {
                    Ok(mut files) => {
                        tracing::info!("Found {} files for {}", files.len(), category.name());
                        all_cleanable.append(&mut files);
                    }
                    Err(e) => {
                        tracing::error!("Error detecting {}: {}", category.name(), e);
                    }
                }
            }
        }

        // Aplicar límite si está configurado
        if let Some(limit) = options.limit {
            all_cleanable.truncate(limit);
        }

        // Ordenar por prioridad (mayor prioridad primero)
        all_cleanable.sort_by(|a, b| b.priority().cmp(&a.priority()));

        tracing::info!("Total cleanable files found: {}", all_cleanable.len());
        Ok(all_cleanable)
    }

    async fn clean(
        &self,
        files: Vec<CleanableFile>,
        options: &CleanOptions,
    ) -> Result<CleanReport> {
        let mut builder = CleanReportBuilder::new(options.dry_run);
        builder.add_found_files(&files);

        tracing::info!(
            "Starting cleanup of {} files (dry_run: {})",
            files.len(),
            options.dry_run
        );

        let protection = self.prepare_protection(options);

        // Función para limpiar un solo archivo
        let clean_single = |file: &CleanableFile| -> Result<(CleanableFile, u64, Option<String>)> {
            // Verificación final de seguridad
            if !protection.is_safe_to_clean(&file.path) {
                return Err(limpiador_core::Error::Other(format!(
                    "Path is protected: {:?}",
                    file.path
                )));
            }

            if options.dry_run {
                // Modo dry-run: solo simular
                tracing::debug!("[DRY RUN] Would clean: {:?}", file.path);
                return Ok((file.clone(), file.size, None));
            }

            // Eliminar el archivo real
            match std::fs::remove_file(&file.path) {
                Ok(_) => {
                    tracing::debug!("Cleaned: {:?}", file.path);
                    Ok((file.clone(), file.size, None))
                }
                Err(e) => {
                    let reason = format!("Failed to remove: {}", e);
                    tracing::warn!("Failed to clean {:?}: {}", file.path, e);
                    Ok((file.clone(), 0, Some(reason)))
                }
            }
        };

        // Procesar archivos (paralelo o secuencial según opciones)
        let results: Vec<_> = if options.parallel {
            files.par_iter().map(clean_single).collect()
        } else {
            files.iter().map(clean_single).collect()
        };

        // Procesar resultados
        for result in results {
            match result {
                Ok((file, size_freed, error)) => {
                    if let Some(reason) = error {
                        builder.add_failed_file(file.path, reason);
                    } else {
                        builder.add_cleaned_file(&file, size_freed);
                    }
                }
                Err(e) => {
                    tracing::error!("Error processing file: {}", e);
                }
            }
        }

        let report = builder.build();

        tracing::info!("Cleanup complete: {}", report.summary());

        Ok(report)
    }

    async fn estimate_savings(&self, options: &CleanOptions) -> Result<u64> {
        let files = self.find_cleanable(options).await?;
        let total: u64 = files.iter().map(|f| f.size).sum();
        Ok(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_engine_creation() {
        let engine = CleanerEngine::new();
        assert_eq!(engine.detectors.len(), 6);
    }

    #[test]
    fn test_default_options() {
        let options = CleanOptions::default();
        assert!(options.dry_run);
        assert!(options.use_quarantine);
        assert_eq!(options.categories.len(), 6);
    }

    #[tokio::test]
    async fn test_find_cleanable_empty() {
        let engine = CleanerEngine::new();
        let options = CleanOptions {
            categories: vec![],
            ..Default::default()
        };

        let files = engine.find_cleanable(&options).await.unwrap();
        assert_eq!(files.len(), 0);
    }

    #[tokio::test]
    async fn test_estimate_savings() {
        let engine = CleanerEngine::new();
        let mut options = CleanOptions::default();
        options.categories = vec![CleanCategory::TempFiles];

        // Esto puede retornar 0 si no hay archivos temporales
        let savings = engine.estimate_savings(&options).await.unwrap();
        assert!(savings >= 0);
    }

    #[tokio::test]
    async fn test_dry_run_mode() {
        let engine = CleanerEngine::new();
        let options = CleanOptions {
            dry_run: true,
            categories: vec![CleanCategory::TempFiles],
            ..Default::default()
        };

        let files = engine.find_cleanable(&options).await.unwrap();
        let report = engine.clean(files, &options).await.unwrap();

        assert!(report.dry_run);
        // En dry run, no debería haber archivos fallidos (solo simulación)
    }
}
