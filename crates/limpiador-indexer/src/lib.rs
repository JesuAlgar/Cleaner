/*!
# Limpiador Indexer

Indexador de disco ultrarrápido con soporte para escaneo incremental.

## Responsabilidades

- **Escaneo de disco**: Traversal rápido con walkdir
- **Escaneo incremental**: USN Journal (Windows), FSEvents (macOS), inotify (Linux)
- **Extracción de metadatos**: tamaño, timestamps, permisos, file-id
- **Hashing parcial**: Primeros/últimos N KB con BLAKE3
- **Detección de enlaces**: Hardlinks y symlinks
- **Pipeline optimizado**: IO secuencial, orden por file-id

## Estrategia

1. **Primera pasada**: Escaneo completo con indexación en DB
2. **Watchers**: Monitorear cambios del sistema de archivos
3. **Updates incrementales**: Solo procesar archivos modificados
4. **Batch processing**: Agrupar por tamaño para máximo ahorro
*/

pub mod hasher;
pub mod metadata;
pub mod scanner;
pub mod watcher;

use limpiador_core::{FileEntry, Result};
use std::path::Path;

pub use hasher::{HashOptions, Hasher};
pub use scanner::Scanner;
pub use watcher::FileWatcher;

/// Trait principal para indexación
#[async_trait::async_trait]
pub trait Indexer: Send + Sync {
    /// Escanea un directorio y retorna entradas de archivos
    async fn scan(&self, root: &Path) -> Result<Vec<FileEntry>>;

    /// Escaneo incremental (solo cambios desde última vez)
    async fn scan_incremental(&self, root: &Path) -> Result<Vec<FileEntry>>;

    /// Obtiene estadísticas del escaneo actual
    fn stats(&self) -> ScanStats;
}

/// Estadísticas de escaneo
#[derive(Debug, Clone, Default)]
pub struct ScanStats {
    pub files_scanned: u64,
    pub dirs_scanned: u64,
    pub bytes_scanned: u64,
    pub errors: u64,
}
