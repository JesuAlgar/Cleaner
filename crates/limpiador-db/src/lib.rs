/*!
# Limpiador Database

Capa de abstracción de base de datos para índices de archivos.

## Estrategia

- **SQLite con WAL**: Para colecciones < 10M archivos
- **RocksDB** (opcional): Para colecciones > 10M archivos
- **Índices compuestos**: (tamaño + hash_parcial), (path), (file_id)
- **Transacciones**: Batch inserts para máximo rendimiento

## Schema

```sql
CREATE TABLE files (
    file_id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    size INTEGER NOT NULL,
    mtime INTEGER NOT NULL,
    atime INTEGER,
    ctime INTEGER,
    file_type TEXT NOT NULL,
    hash_partial BLOB,
    hash_full BLOB,
    perceptual_hash BLOB,
    flags TEXT NOT NULL,
    UNIQUE(path)
);

CREATE INDEX idx_size_hash ON files(size, hash_partial);
CREATE INDEX idx_hash_full ON files(hash_full);
CREATE INDEX idx_mtime ON files(mtime);
```
*/

pub mod models;
pub mod sqlite;

use limpiador_core::{FileEntry, HashDigest, Result};
use std::path::Path;

pub use sqlite::SqliteDatabase;

/// Trait principal para operaciones de base de datos
#[async_trait::async_trait]
pub trait Database: Send + Sync {
    /// Inserta una entrada de archivo
    async fn insert_file(&mut self, entry: &FileEntry) -> Result<()>;

    /// Inserta múltiples entradas en batch
    async fn insert_files_batch(&mut self, entries: &[FileEntry]) -> Result<()>;

    /// Busca archivos por hash parcial
    async fn find_by_partial_hash(&self, hash: &HashDigest) -> Result<Vec<FileEntry>>;

    /// Busca archivos por hash completo
    async fn find_by_full_hash(&self, hash: &HashDigest) -> Result<Vec<FileEntry>>;

    /// Busca archivos por tamaño
    async fn find_by_size(&self, size: u64) -> Result<Vec<FileEntry>>;

    /// Busca archivo por path
    async fn find_by_path(&self, path: &Path) -> Result<Option<FileEntry>>;

    /// Recupera todos los archivos almacenados
    async fn list_all_files(&self) -> Result<Vec<FileEntry>>;

    /// Actualiza un archivo existente
    async fn update_file(&mut self, entry: &FileEntry) -> Result<()>;

    /// Elimina un archivo
    async fn delete_file(&mut self, path: &Path) -> Result<()>;

    /// Obtiene estadísticas de la base de datos
    async fn stats(&self) -> Result<DatabaseStats>;

    /// Vacía la base de datos
    async fn clear(&mut self) -> Result<()>;
}

/// Estadísticas de la base de datos
#[derive(Debug, Clone, Default)]
pub struct DatabaseStats {
    pub total_files: u64,
    pub total_size: u64,
    pub files_with_partial_hash: u64,
    pub files_with_full_hash: u64,
    pub database_size_bytes: u64,
}
