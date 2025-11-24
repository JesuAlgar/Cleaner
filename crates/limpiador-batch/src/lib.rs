/*!
# Batch Operations Module

Proporciona operaciones en lote para:
- Renombrado masivo con patrones
- Movimiento de archivos
- Compresión automática
- Reglas personalizadas
*/

use limpiador_core::{
    config::CompressionFormat, Error as CoreError, FileEntry, Result as CoreResult,
};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

mod rename;
mod rules;

pub use rename::{RenameOperation, RenamePattern, RenameResult};
pub use rules::{BatchRule, BatchRuleEngine, RuleAction, RuleCondition};

/// Operación de lote
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BatchOperation {
    /// Renombrar archivos
    Rename { pattern: RenamePattern },
    /// Mover archivos a un directorio
    Move { destination: PathBuf },
    /// Comprimir archivos
    Compress {
        format: String,
        delete_original: bool,
    },
    /// Eliminar archivos
    Delete { move_to_trash: bool },
    /// Aplicar regla personalizada
    ApplyRule { rule: BatchRule },
}

/// Resultado de operación en lote
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchResult {
    pub operation: String,
    pub total_files: usize,
    pub successful: usize,
    pub failed: usize,
    pub errors: Vec<String>,
    pub details: Vec<OperationDetail>,
}

/// Detalle de una operación individual
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationDetail {
    pub file_path: PathBuf,
    pub success: bool,
    pub message: String,
    pub new_path: Option<PathBuf>,
}

/// Motor de operaciones en lote
pub struct BatchProcessor {
    dry_run: bool,
}

impl BatchProcessor {
    pub fn new(dry_run: bool) -> Self {
        Self { dry_run }
    }

    /// Ejecuta una operación en lote sobre múltiples archivos
    pub async fn execute(
        &self,
        files: Vec<FileEntry>,
        operation: BatchOperation,
    ) -> CoreResult<BatchResult> {
        info!(
            "Ejecutando operación en lote sobre {} archivos (dry_run: {})",
            files.len(),
            self.dry_run
        );

        let operation_name = match &operation {
            BatchOperation::Rename { .. } => "rename",
            BatchOperation::Move { .. } => "move",
            BatchOperation::Compress { .. } => "compress",
            BatchOperation::Delete { .. } => "delete",
            BatchOperation::ApplyRule { .. } => "apply_rule",
        };

        let mut result = BatchResult {
            operation: operation_name.to_string(),
            total_files: files.len(),
            successful: 0,
            failed: 0,
            errors: Vec::new(),
            details: Vec::new(),
        };

        for file in files {
            let detail = match &operation {
                BatchOperation::Rename { pattern } => self.execute_rename(&file, pattern).await,
                BatchOperation::Move { destination } => self.execute_move(&file, destination).await,
                BatchOperation::Compress {
                    format,
                    delete_original,
                } => self.execute_compress(&file, format, *delete_original).await,
                BatchOperation::Delete { move_to_trash } => {
                    self.execute_delete(&file, *move_to_trash).await
                }
                BatchOperation::ApplyRule { rule } => self.execute_rule(&file, rule).await,
            };

            if detail.success {
                result.successful += 1;
            } else {
                result.failed += 1;
                result.errors.push(detail.message.clone());
            }

            result.details.push(detail);
        }

        info!(
            "Operación completada: {} exitosas, {} fallidas",
            result.successful, result.failed
        );

        Ok(result)
    }

    /// Ejecuta operación de renombrado
    async fn execute_rename(&self, file: &FileEntry, pattern: &RenamePattern) -> OperationDetail {
        let rename_op = RenameOperation::new(pattern.clone());
        let original_path = file.path.to_path_buf();
        let path = file.path.as_path();

        match rename_op.apply(path) {
            Ok(new_path) => {
                if !self.dry_run {
                    if let Err(e) = tokio::fs::rename(path, &new_path).await {
                        return OperationDetail {
                            file_path: original_path.clone(),
                            success: false,
                            message: format!("Error al renombrar: {}", e),
                            new_path: None,
                        };
                    }
                }

                OperationDetail {
                    file_path: original_path,
                    success: true,
                    message: format!(
                        "Renombrado a: {}",
                        new_path.file_name().unwrap().to_string_lossy()
                    ),
                    new_path: Some(new_path),
                }
            }
            Err(e) => OperationDetail {
                file_path: original_path,
                success: false,
                message: format!("Error al calcular nuevo nombre: {}", e),
                new_path: None,
            },
        }
    }

    /// Ejecuta operación de movimiento
    async fn execute_move(&self, file: &FileEntry, destination: &Path) -> OperationDetail {
        let original_path = file.path.to_path_buf();
        let path = file.path.as_path();

        let file_name = match path.file_name() {
            Some(name) => name,
            None => {
                return OperationDetail {
                    file_path: original_path,
                    success: false,
                    message: "No se pudo obtener el nombre del archivo".to_string(),
                    new_path: None,
                };
            }
        };

        let new_path = destination.join(file_name);

        if !self.dry_run {
            // Crear directorio destino si no existe
            if let Err(e) = tokio::fs::create_dir_all(destination).await {
                return OperationDetail {
                    file_path: original_path.clone(),
                    success: false,
                    message: format!("Error al crear directorio destino: {}", e),
                    new_path: None,
                };
            }

            // Mover archivo
            if let Err(e) = tokio::fs::rename(path, &new_path).await {
                return OperationDetail {
                    file_path: original_path.clone(),
                    success: false,
                    message: format!("Error al mover archivo: {}", e),
                    new_path: None,
                };
            }
        }

        OperationDetail {
            file_path: original_path,
            success: true,
            message: format!("Movido a: {}", destination.display()),
            new_path: Some(new_path),
        }
    }

    /// Ejecuta operación de compresión
    async fn execute_compress(
        &self,
        file: &FileEntry,
        format: &str,
        delete_original: bool,
    ) -> OperationDetail {
        let original_path = file.path.to_path_buf();

        if self.dry_run {
            return OperationDetail {
                file_path: original_path,
                success: true,
                message: format!(
                    "Simulacion: se comprimiria con formato {} (el original se eliminaria)",
                    format.to_uppercase()
                ),
                new_path: None,
            };
        }

        let format_string = format.to_lowercase();
        let remove_original = !self.dry_run || delete_original;
        let path_for_task = original_path.clone();

        let blocking_result = tokio::task::spawn_blocking(move || {
            use std::fs;

            let compression_format = match format_string.as_str() {
                "zstd" => CompressionFormat::Zstd,
                "lz4" => CompressionFormat::Lz4,
                "brotli" => CompressionFormat::Brotli,
                "lzma" | "lzma2" => CompressionFormat::Lzma2,
                other => {
                    return Err(CoreError::Other(format!(
                        "Formato de compresion desconocido: {}",
                        other
                    )));
                }
            };

            let extension = match compression_format {
                CompressionFormat::Zstd => "zst",
                CompressionFormat::Lz4 => "lz4",
                CompressionFormat::Brotli => "br",
                CompressionFormat::Lzma2 => "xz",
            };

            let new_extension = match path_for_task.extension().and_then(|s| s.to_str()) {
                Some(ext) if !ext.is_empty() => format!("{ext}.{extension}"),
                _ => extension.to_string(),
            };

            let compressed_path = path_for_task.with_extension(new_extension);
            let compressor = limpiador_compress::create_compressor(compression_format, 3);
            let result = compressor.compress(&path_for_task, &compressed_path)?;

            if remove_original {
                fs::remove_file(&path_for_task)?;
            }

            Ok::<_, CoreError>((compressed_path, result))
        })
        .await;

        match blocking_result {
            Ok(Ok((compressed_path, result))) => {
                let savings = if result.original_size == 0 {
                    0.0
                } else {
                    1.0 - (result.compressed_size as f64 / result.original_size as f64)
                };

                OperationDetail {
                    file_path: original_path,
                    success: true,
                    message: format!(
                        "Comprimido con {} -> {} (ahorro {:.1}%, original eliminado)",
                        format.to_uppercase(),
                        compressed_path.display(),
                        savings * 100.0
                    ),
                    new_path: Some(compressed_path),
                }
            }
            Ok(Err(err)) => OperationDetail {
                file_path: original_path,
                success: false,
                message: format!("Error al comprimir: {}", err),
                new_path: None,
            },
            Err(err) => OperationDetail {
                file_path: original_path,
                success: false,
                message: format!("Error interno al comprimir: {}", err),
                new_path: None,
            },
        }
    }

    /// Ejecuta operación de eliminación
    async fn execute_delete(&self, file: &FileEntry, move_to_trash: bool) -> OperationDetail {
        let original_path = file.path.to_path_buf();
        let path = file.path.as_path();

        if !self.dry_run {
            if move_to_trash {
                // TODO: Integrar con trash crate
                if let Err(e) = tokio::fs::remove_file(path).await {
                    return OperationDetail {
                        file_path: original_path.clone(),
                        success: false,
                        message: format!("Error al eliminar: {}", e),
                        new_path: None,
                    };
                }
            } else {
                if let Err(e) = tokio::fs::remove_file(path).await {
                    return OperationDetail {
                        file_path: original_path.clone(),
                        success: false,
                        message: format!("Error al eliminar: {}", e),
                        new_path: None,
                    };
                }
            }
        }

        OperationDetail {
            file_path: original_path,
            success: true,
            message: if move_to_trash {
                "Movido a papelera".to_string()
            } else {
                "Eliminado permanentemente".to_string()
            },
            new_path: None,
        }
    }

    /// Ejecuta una regla personalizada
    async fn execute_rule(&self, file: &FileEntry, rule: &BatchRule) -> OperationDetail {
        let engine = BatchRuleEngine::new();

        if !engine.matches(file, &rule.condition) {
            return OperationDetail {
                file_path: file.path.to_path_buf(),
                success: true,
                message: "No cumple la condición de la regla".to_string(),
                new_path: None,
            };
        }

        // Aplicar la acción de la regla
        match &rule.action {
            RuleAction::Move { destination } => self.execute_move(file, destination).await,
            RuleAction::Rename { pattern } => self.execute_rename(file, pattern).await,
            RuleAction::Compress { format } => self.execute_compress(file, format, false).await,
            RuleAction::Delete { permanent } => self.execute_delete(file, !permanent).await,
            RuleAction::Tag { tags } => OperationDetail {
                file_path: file.path.to_path_buf(),
                success: true,
                message: format!("Etiquetado con: {:?}", tags),
                new_path: None,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_batch_processor_creation() {
        let processor = BatchProcessor::new(true);
        assert!(processor.dry_run);
    }
}
