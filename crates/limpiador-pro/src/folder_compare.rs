/*!
# Folder Comparison

Comparación avanzada de carpetas para identificar diferencias, duplicados
y sincronización.

## Características

- Comparación bidireccional de directorios
- Detección de archivos idénticos, diferentes, únicos
- Comparación por contenido (hash) o metadatos
- Sugerencias de sincronización
- Análisis de diferencias de tamaño

## Modos de Comparación

- **Content**: Compara contenido usando hashes (más preciso, más lento)
- **Metadata**: Compara solo metadatos (más rápido)
- **Hybrid**: Combina ambos métodos
*/

use blake3::Hasher;
use limpiador_core::{FileEntry, FileSize};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tracing::{debug, info};
use walkdir::WalkDir;

/// Modo de comparación
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparisonMode {
    /// Comparación por contenido (hash)
    Content,
    /// Comparación por metadatos (tamaño + timestamp)
    Metadata,
    /// Híbrido (metadata primero, luego content si es necesario)
    Hybrid,
}

/// Estado de un archivo en la comparación
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    /// Archivo idéntico en ambos lados
    Identical,
    /// Archivo existe solo en la carpeta izquierda
    LeftOnly,
    /// Archivo existe solo en la carpeta derecha
    RightOnly,
    /// Archivo existe en ambos lados pero con diferente contenido
    Different,
    /// Archivo más nuevo en la izquierda
    NewerLeft,
    /// Archivo más nuevo en la derecha
    NewerRight,
}

/// Entrada de comparación
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComparisonEntry {
    pub relative_path: PathBuf,
    pub status: FileStatus,
    pub left_info: Option<FileInfo>,
    pub right_info: Option<FileInfo>,
}

/// Información de archivo
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileInfo {
    pub full_path: PathBuf,
    pub size: u64,
    pub modified: i64,
    pub hash: Option<String>,
}

/// Resultado de comparación de carpetas
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FolderComparisonResult {
    pub left_path: PathBuf,
    pub right_path: PathBuf,
    pub mode: ComparisonMode,
    pub entries: Vec<ComparisonEntry>,
    pub summary: ComparisonSummary,
}

/// Resumen de comparación
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComparisonSummary {
    pub total_files: usize,
    pub identical: usize,
    pub left_only: usize,
    pub right_only: usize,
    pub different: usize,
    pub newer_left: usize,
    pub newer_right: usize,
    pub size_difference: i64, // Diferencia de tamaño (left - right)
}

/// Acción de sincronización sugerida
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncAction {
    /// Copiar de izquierda a derecha
    CopyLeftToRight { path: PathBuf },
    /// Copiar de derecha a izquierda
    CopyRightToLeft { path: PathBuf },
    /// Eliminar de izquierda
    DeleteLeft { path: PathBuf },
    /// Eliminar de derecha
    DeleteRight { path: PathBuf },
    /// Sin acción necesaria
    NoAction { path: PathBuf },
}

/// Comparador de carpetas
pub struct FolderComparator {
    mode: ComparisonMode,
    follow_symlinks: bool,
    exclude_patterns: Vec<String>,
}

impl FolderComparator {
    pub fn new(mode: ComparisonMode) -> Self {
        Self {
            mode,
            follow_symlinks: false,
            exclude_patterns: Vec::new(),
        }
    }

    pub fn with_follow_symlinks(mut self, follow: bool) -> Self {
        self.follow_symlinks = follow;
        self
    }

    pub fn with_exclude_patterns(mut self, patterns: Vec<String>) -> Self {
        self.exclude_patterns = patterns;
        self
    }

    /// Compara dos carpetas
    pub fn compare(
        &self,
        left_path: &Path,
        right_path: &Path,
    ) -> Result<FolderComparisonResult, std::io::Error> {
        info!(
            "Comparando carpetas: {} vs {}",
            left_path.display(),
            right_path.display()
        );

        // Escanear ambas carpetas
        let left_files = self.scan_directory(left_path)?;
        let right_files = self.scan_directory(right_path)?;

        // Crear mapas por ruta relativa
        let left_map = self.create_file_map(&left_files, left_path);
        let right_map = self.create_file_map(&right_files, right_path);

        // Comparar archivos
        let mut entries = Vec::new();
        let mut all_paths: Vec<_> = left_map.keys().chain(right_map.keys()).collect();
        all_paths.sort();
        all_paths.dedup();

        for rel_path in all_paths {
            let left_info = left_map.get(rel_path);
            let right_info = right_map.get(rel_path);

            let status = self.determine_status(left_info, right_info);

            entries.push(ComparisonEntry {
                relative_path: rel_path.clone(),
                status,
                left_info: left_info.cloned(),
                right_info: right_info.cloned(),
            });
        }

        // Calcular resumen
        let summary = self.calculate_summary(&entries);

        Ok(FolderComparisonResult {
            left_path: left_path.to_path_buf(),
            right_path: right_path.to_path_buf(),
            mode: self.mode,
            entries,
            summary,
        })
    }

    /// Escanea un directorio y retorna lista de archivos
    fn scan_directory(&self, root: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
        let walker = WalkDir::new(root)
            .follow_links(self.follow_symlinks)
            .into_iter();

        let files: Vec<PathBuf> = walker
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .map(|e| e.path().to_path_buf())
            .filter(|p| !self.should_exclude(p))
            .collect();

        Ok(files)
    }

    /// Verifica si un archivo debe ser excluido
    fn should_exclude(&self, path: &Path) -> bool {
        let path_str = path.to_string_lossy();

        for pattern in &self.exclude_patterns {
            if path_str.contains(pattern) {
                return true;
            }
        }

        false
    }

    /// Crea un mapa de archivos por ruta relativa
    fn create_file_map(&self, files: &[PathBuf], root: &Path) -> HashMap<PathBuf, FileInfo> {
        let mut map = HashMap::new();

        for file in files {
            if let Ok(rel_path) = file.strip_prefix(root) {
                if let Ok(metadata) = std::fs::metadata(file) {
                    let modified = metadata
                        .modified()
                        .ok()
                        .and_then(|t| {
                            t.duration_since(std::time::UNIX_EPOCH)
                                .ok()
                                .map(|d| d.as_secs() as i64)
                        })
                        .unwrap_or(0);

                    let hash = if self.mode == ComparisonMode::Content
                        || self.mode == ComparisonMode::Hybrid
                    {
                        self.calculate_hash(file).ok()
                    } else {
                        None
                    };

                    map.insert(
                        rel_path.to_path_buf(),
                        FileInfo {
                            full_path: file.clone(),
                            size: metadata.len(),
                            modified,
                            hash,
                        },
                    );
                }
            }
        }

        map
    }

    /// Calcula el hash de un archivo
    fn calculate_hash(&self, path: &Path) -> Result<String, std::io::Error> {
        let mut hasher = Hasher::new();
        let data = std::fs::read(path)?;
        hasher.update(&data);
        Ok(hasher.finalize().to_hex().to_string())
    }

    /// Determina el estado de un archivo
    fn determine_status(&self, left: Option<&FileInfo>, right: Option<&FileInfo>) -> FileStatus {
        match (left, right) {
            (Some(l), Some(r)) => {
                // Ambos lados existen
                match self.mode {
                    ComparisonMode::Content => {
                        if l.hash == r.hash {
                            FileStatus::Identical
                        } else {
                            FileStatus::Different
                        }
                    }

                    ComparisonMode::Metadata => {
                        if l.size == r.size && l.modified == r.modified {
                            FileStatus::Identical
                        } else if l.modified > r.modified {
                            FileStatus::NewerLeft
                        } else if l.modified < r.modified {
                            FileStatus::NewerRight
                        } else {
                            FileStatus::Different
                        }
                    }

                    ComparisonMode::Hybrid => {
                        if l.size != r.size {
                            FileStatus::Different
                        } else if l.hash.is_some() && r.hash.is_some() {
                            if l.hash == r.hash {
                                FileStatus::Identical
                            } else {
                                FileStatus::Different
                            }
                        } else if l.modified == r.modified {
                            FileStatus::Identical
                        } else if l.modified > r.modified {
                            FileStatus::NewerLeft
                        } else {
                            FileStatus::NewerRight
                        }
                    }
                }
            }

            (Some(_), None) => FileStatus::LeftOnly,
            (None, Some(_)) => FileStatus::RightOnly,
            (None, None) => unreachable!(),
        }
    }

    /// Calcula el resumen de la comparación
    fn calculate_summary(&self, entries: &[ComparisonEntry]) -> ComparisonSummary {
        let mut summary = ComparisonSummary {
            total_files: entries.len(),
            identical: 0,
            left_only: 0,
            right_only: 0,
            different: 0,
            newer_left: 0,
            newer_right: 0,
            size_difference: 0,
        };

        for entry in entries {
            match entry.status {
                FileStatus::Identical => summary.identical += 1,
                FileStatus::LeftOnly => summary.left_only += 1,
                FileStatus::RightOnly => summary.right_only += 1,
                FileStatus::Different => summary.different += 1,
                FileStatus::NewerLeft => summary.newer_left += 1,
                FileStatus::NewerRight => summary.newer_right += 1,
            }

            // Calcular diferencia de tamaño
            let left_size = entry.left_info.as_ref().map(|i| i.size as i64).unwrap_or(0);
            let right_size = entry
                .right_info
                .as_ref()
                .map(|i| i.size as i64)
                .unwrap_or(0);
            summary.size_difference += left_size - right_size;
        }

        summary
    }

    /// Genera sugerencias de sincronización
    pub fn suggest_sync_actions(
        &self,
        result: &FolderComparisonResult,
        sync_direction: SyncDirection,
    ) -> Vec<SyncAction> {
        let mut actions = Vec::new();

        for entry in &result.entries {
            let action = match (sync_direction, &entry.status) {
                // Sincronizar de izquierda a derecha
                (SyncDirection::LeftToRight, FileStatus::LeftOnly)
                | (SyncDirection::LeftToRight, FileStatus::NewerLeft) => {
                    SyncAction::CopyLeftToRight {
                        path: entry.relative_path.clone(),
                    }
                }
                (SyncDirection::LeftToRight, FileStatus::RightOnly) => SyncAction::DeleteRight {
                    path: entry.relative_path.clone(),
                },

                // Sincronizar de derecha a izquierda
                (SyncDirection::RightToLeft, FileStatus::RightOnly)
                | (SyncDirection::RightToLeft, FileStatus::NewerRight) => {
                    SyncAction::CopyRightToLeft {
                        path: entry.relative_path.clone(),
                    }
                }
                (SyncDirection::RightToLeft, FileStatus::LeftOnly) => SyncAction::DeleteLeft {
                    path: entry.relative_path.clone(),
                },

                // Bidireccional (más nuevo gana)
                (SyncDirection::TwoWay, FileStatus::NewerLeft) => SyncAction::CopyLeftToRight {
                    path: entry.relative_path.clone(),
                },
                (SyncDirection::TwoWay, FileStatus::NewerRight) => SyncAction::CopyRightToLeft {
                    path: entry.relative_path.clone(),
                },
                (SyncDirection::TwoWay, FileStatus::LeftOnly) => SyncAction::CopyLeftToRight {
                    path: entry.relative_path.clone(),
                },
                (SyncDirection::TwoWay, FileStatus::RightOnly) => SyncAction::CopyRightToLeft {
                    path: entry.relative_path.clone(),
                },

                _ => SyncAction::NoAction {
                    path: entry.relative_path.clone(),
                },
            };

            actions.push(action);
        }

        actions
    }
}

/// Dirección de sincronización
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncDirection {
    /// Sincronizar de izquierda a derecha
    LeftToRight,
    /// Sincronizar de derecha a izquierda
    RightToLeft,
    /// Sincronización bidireccional (más nuevo gana)
    TwoWay,
}

impl Default for FolderComparator {
    fn default() -> Self {
        Self::new(ComparisonMode::Hybrid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_comparison_mode() {
        let comparator = FolderComparator::new(ComparisonMode::Content);
        assert_eq!(comparator.mode, ComparisonMode::Content);
    }

    #[test]
    fn test_should_exclude() {
        let comparator = FolderComparator::new(ComparisonMode::Metadata)
            .with_exclude_patterns(vec![".git".to_string(), "node_modules".to_string()]);

        assert!(comparator.should_exclude(Path::new("/test/.git/config")));
        assert!(comparator.should_exclude(Path::new("/test/node_modules/package")));
        assert!(!comparator.should_exclude(Path::new("/test/src/main.rs")));
    }
}
