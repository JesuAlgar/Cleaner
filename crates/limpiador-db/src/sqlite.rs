/*!
# SQLite Implementation

Implementación con SQLite + WAL optimizado para máximo rendimiento.
Soporta hasta 10M de archivos con queries sub-segundo usando índices compuestos.
*/

use crate::{Database, DatabaseStats};
use chrono;
use limpiador_core::{
    types::{FileFlags, FilePermissions},
    FileEntry, FileId, FileMetadata, FilePath, FileSize, FileType, HashDigest, Result, Timestamp,
};
use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Versión del schema de la base de datos (para migraciones)
const SCHEMA_VERSION: i32 = 1;

pub struct SqliteDatabase {
    conn: Arc<Mutex<Connection>>,
}

impl SqliteDatabase {
    /// Crea o abre una base de datos SQLite con optimizaciones de rendimiento
    pub fn new(db_path: &Path) -> Result<Self> {
        let conn = Connection::open(db_path)?;

        // Configuración para máximo rendimiento
        // WAL permite lecturas concurrentes mientras se escribe
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -64000;
             PRAGMA temp_store = MEMORY;
             PRAGMA mmap_size = 30000000000;
             PRAGMA page_size = 4096;
             PRAGMA auto_vacuum = INCREMENTAL;",
        )?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.initialize_schema()?;

        Ok(db)
    }

    /// Crea base de datos en memoria (útil para tests)
    pub fn in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;

        conn.execute_batch(
            "PRAGMA synchronous = OFF;
             PRAGMA cache_size = -64000;
             PRAGMA temp_store = MEMORY;",
        )?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.initialize_schema()?;

        Ok(db)
    }

    /// Inicializa schema con sistema de versiones para migraciones
    fn initialize_schema(&self) -> Result<()> {
        // Tabla de metadata del schema
        self.conn.lock().unwrap().execute(
            "CREATE TABLE IF NOT EXISTS schema_version (
                version INTEGER PRIMARY KEY,
                applied_at INTEGER NOT NULL
            )",
            [],
        )?;

        // Verificar versión actual
        let current_version: Option<i32> = self
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT version FROM schema_version ORDER BY version DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .optional()?;

        match current_version {
            None => {
                // Primera instalación
                self.create_tables()?;
                self.apply_migration(SCHEMA_VERSION)?;
            }
            Some(v) if v < SCHEMA_VERSION => {
                // Migración necesaria
                self.migrate_schema(v, SCHEMA_VERSION)?;
            }
            _ => {
                // Schema actualizado
            }
        }

        Ok(())
    }

    /// Crea todas las tablas e índices
    fn create_tables(&self) -> Result<()> {
        self.conn.lock().unwrap().execute_batch(
            "CREATE TABLE IF NOT EXISTS files (
                file_id INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE,
                size INTEGER NOT NULL,
                mtime INTEGER NOT NULL,
                atime INTEGER,
                ctime INTEGER,
                file_type TEXT NOT NULL,
                readonly INTEGER NOT NULL DEFAULT 0,
                hidden INTEGER NOT NULL DEFAULT 0,
                system INTEGER NOT NULL DEFAULT 0,
                hash_partial BLOB,
                hash_full BLOB,
                perceptual_hash BLOB,
                flags TEXT NOT NULL,
                indexed_at INTEGER NOT NULL
            );

            -- Índice compuesto para búsqueda de duplicados (tamaño + hash)
            CREATE INDEX IF NOT EXISTS idx_size_hash_partial
                ON files(size, hash_partial) WHERE hash_partial IS NOT NULL;

            -- Índice para hash completo (búsqueda exacta)
            CREATE INDEX IF NOT EXISTS idx_hash_full
                ON files(hash_full) WHERE hash_full IS NOT NULL;

            -- Índice para búsqueda por tamaño (fase 1 de duplicados)
            CREATE INDEX IF NOT EXISTS idx_size ON files(size);

            -- Índice para búsqueda por tiempo modificado
            CREATE INDEX IF NOT EXISTS idx_mtime ON files(mtime);

            -- Índice para archivos sin hash (pendientes)
            CREATE INDEX IF NOT EXISTS idx_no_hash
                ON files(size) WHERE hash_partial IS NULL;

            -- Tabla para grupos de duplicados detectados
            CREATE TABLE IF NOT EXISTS duplicate_groups (
                group_id TEXT PRIMARY KEY,
                created_at INTEGER NOT NULL,
                total_files INTEGER NOT NULL,
                total_size INTEGER NOT NULL,
                potential_savings INTEGER NOT NULL,
                similarity_type TEXT NOT NULL
            );

            -- Relación muchos-a-muchos entre archivos y grupos
            CREATE TABLE IF NOT EXISTS duplicate_group_members (
                group_id TEXT NOT NULL,
                file_id INTEGER NOT NULL,
                is_keeper INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (group_id, file_id),
                FOREIGN KEY (group_id) REFERENCES duplicate_groups(group_id),
                FOREIGN KEY (file_id) REFERENCES files(file_id)
            );

            CREATE INDEX IF NOT EXISTS idx_group_members
                ON duplicate_group_members(group_id);",
        )?;

        Ok(())
    }

    /// Aplica una migración de schema
    fn apply_migration(&self, version: i32) -> Result<()> {
        self.conn.lock().unwrap().execute(
            "INSERT INTO schema_version (version, applied_at) VALUES (?1, ?2)",
            params![version, chrono::Utc::now().timestamp()],
        )?;
        Ok(())
    }

    /// Migra schema de una versión a otra
    fn migrate_schema(&self, from: i32, to: i32) -> Result<()> {
        tracing::info!("Migrating schema from version {} to {}", from, to);

        // Placeholder para futuras migraciones
        // match (from, to) {
        //     (1, 2) => { /* migración específica */ }
        //     _ => {}
        // }

        self.apply_migration(to)?;
        Ok(())
    }

    /// Convierte HashDigest a bytes para almacenamiento
    fn hash_to_bytes(hash: &HashDigest) -> Vec<u8> {
        match hash {
            HashDigest::Blake3(bytes) | HashDigest::Sha256(bytes) => bytes.to_vec(),
            HashDigest::Partial { bytes, .. } => bytes.clone(),
        }
    }

    /// Convierte bytes a HashDigest (asume BLAKE3 por defecto)
    fn bytes_to_hash(bytes: Vec<u8>) -> Option<HashDigest> {
        if bytes.len() == 32 {
            let mut arr = [0u8; 32];
            arr.copy_from_slice(&bytes);
            Some(HashDigest::Blake3(arr))
        } else {
            None
        }
    }

    /// Reconstruye FileEntry desde una row de SQLite
    fn row_to_file_entry(&self, row: &rusqlite::Row) -> rusqlite::Result<FileEntry> {
        let file_id: i64 = row.get(0)?;
        let path: String = row.get(1)?;
        let size: i64 = row.get(2)?;
        let mtime: i64 = row.get(3)?;
        let atime: Option<i64> = row.get(4)?;
        let ctime: Option<i64> = row.get(5)?;
        let file_type_str: String = row.get(6)?;
        let readonly: bool = row.get(7)?;
        let hidden: bool = row.get(8)?;
        let system: bool = row.get(9)?;
        let hash_partial: Option<Vec<u8>> = row.get(10)?;
        let hash_full: Option<Vec<u8>> = row.get(11)?;
        let flags_json: String = row.get(13)?;

        // Parsear file_type desde string
        let file_type = match file_type_str.as_str() {
            "Regular" => FileType::Regular,
            "Directory" => FileType::Directory,
            "Symlink" => FileType::Symlink,
            _ => FileType::Regular,
        };

        let permissions = FilePermissions {
            readonly,
            hidden,
            system,
        };

        let metadata = FileMetadata {
            size: FileSize(size as u64),
            modified_time: Timestamp(mtime),
            accessed_time: atime.map(Timestamp),
            created_time: ctime.map(Timestamp),
            file_type,
            permissions,
        };

        let flags: FileFlags = serde_json::from_str(&flags_json).unwrap_or_default();

        Ok(FileEntry {
            id: FileId(file_id as u64),
            path: FilePath::new(PathBuf::from(path)),
            metadata,
            hash_partial: hash_partial.and_then(Self::bytes_to_hash),
            hash_full: hash_full.and_then(Self::bytes_to_hash),
            perceptual_hash: None,
            flags,
        })
    }

    /// Optimiza la base de datos (ejecutar periódicamente)
    pub fn optimize(&self) -> Result<()> {
        tracing::info!("Optimizing database...");

        // ANALYZE actualiza estadísticas del query planner
        self.conn.lock().unwrap().execute("ANALYZE", [])?;

        // VACUUM recupera espacio de registros borrados
        self.conn
            .lock()
            .unwrap()
            .execute("PRAGMA incremental_vacuum", [])?;

        Ok(())
    }

    /// Checkpoint del WAL (fusiona cambios al archivo principal)
    pub fn checkpoint(&self) -> Result<()> {
        self.conn
            .lock()
            .unwrap()
            .execute("PRAGMA wal_checkpoint(TRUNCATE)", [])?;
        Ok(())
    }
}

#[async_trait::async_trait]
impl Database for SqliteDatabase {
    /// Inserta un solo archivo en la base de datos
    async fn insert_file(&mut self, entry: &FileEntry) -> Result<()> {
        let hash_partial = entry.hash_partial.as_ref().map(Self::hash_to_bytes);
        let hash_full = entry.hash_full.as_ref().map(Self::hash_to_bytes);

        self.conn.lock().unwrap().execute(
            "INSERT OR REPLACE INTO files
             (file_id, path, size, mtime, atime, ctime, file_type, readonly, hidden, system,
              hash_partial, hash_full, perceptual_hash, flags, indexed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                entry.id.0 as i64,
                entry.path.as_path().to_string_lossy(),
                entry.metadata.size.0 as i64,
                entry.metadata.modified_time.0,
                entry.metadata.accessed_time.map(|t| t.0),
                entry.metadata.created_time.map(|t| t.0),
                format!("{:?}", entry.metadata.file_type),
                entry.metadata.permissions.readonly,
                entry.metadata.permissions.hidden,
                entry.metadata.permissions.system,
                hash_partial,
                hash_full,
                None::<Vec<u8>>, // perceptual_hash por ahora
                serde_json::to_string(&entry.flags).unwrap_or_default(),
                chrono::Utc::now().timestamp(),
            ],
        )?;

        Ok(())
    }

    /// Inserta múltiples archivos en una transacción (mucho más rápido)
    async fn insert_files_batch(&mut self, entries: &[FileEntry]) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }

        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let now = chrono::Utc::now().timestamp();

        // Preparar statement una sola vez para reusarlo
        let mut stmt = tx.prepare(
            "INSERT OR REPLACE INTO files
             (file_id, path, size, mtime, atime, ctime, file_type, readonly, hidden, system,
              hash_partial, hash_full, perceptual_hash, flags, indexed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        )?;

        for entry in entries {
            let hash_partial = entry.hash_partial.as_ref().map(Self::hash_to_bytes);
            let hash_full = entry.hash_full.as_ref().map(Self::hash_to_bytes);

            stmt.execute(params![
                entry.id.0 as i64,
                entry.path.as_path().to_string_lossy(),
                entry.metadata.size.0 as i64,
                entry.metadata.modified_time.0,
                entry.metadata.accessed_time.map(|t| t.0),
                entry.metadata.created_time.map(|t| t.0),
                format!("{:?}", entry.metadata.file_type),
                entry.metadata.permissions.readonly,
                entry.metadata.permissions.hidden,
                entry.metadata.permissions.system,
                hash_partial,
                hash_full,
                None::<Vec<u8>>,
                serde_json::to_string(&entry.flags).unwrap_or_default(),
                now,
            ])?;
        }

        drop(stmt);
        tx.commit()?;

        tracing::debug!("Inserted {} files in batch", entries.len());
        Ok(())
    }

    /// Busca archivos por hash parcial (para encontrar candidatos a duplicados)
    async fn find_by_partial_hash(&self, hash: &HashDigest) -> Result<Vec<FileEntry>> {
        let hash_bytes = Self::hash_to_bytes(hash);

        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT file_id, path, size, mtime, atime, ctime, file_type, readonly, hidden, system,
                    hash_partial, hash_full, perceptual_hash, flags
             FROM files
             WHERE hash_partial = ?1",
        )?;

        let entries = stmt
            .query_map(params![hash_bytes], |row| self.row_to_file_entry(row))?
            .filter_map(|r| r.ok())
            .collect();

        Ok(entries)
    }

    /// Busca archivos por hash completo (duplicados exactos confirmados)
    async fn find_by_full_hash(&self, hash: &HashDigest) -> Result<Vec<FileEntry>> {
        let hash_bytes = Self::hash_to_bytes(hash);

        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT file_id, path, size, mtime, atime, ctime, file_type, readonly, hidden, system,
                    hash_partial, hash_full, perceptual_hash, flags
             FROM files
             WHERE hash_full = ?1",
        )?;

        let entries = stmt
            .query_map(params![hash_bytes], |row| self.row_to_file_entry(row))?
            .filter_map(|r| r.ok())
            .collect();

        Ok(entries)
    }

    /// Busca archivos por tamaño (primera fase de detección de duplicados)
    async fn find_by_size(&self, size: u64) -> Result<Vec<FileEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT file_id, path, size, mtime, atime, ctime, file_type, readonly, hidden, system,
                    hash_partial, hash_full, perceptual_hash, flags
             FROM files
             WHERE size = ?1
             ORDER BY file_id",
        )?;

        let entries = stmt
            .query_map(params![size as i64], |row| self.row_to_file_entry(row))?
            .filter_map(|r| r.ok())
            .collect();

        Ok(entries)
    }

    /// Busca un archivo específico por path
    async fn find_by_path(&self, path: &Path) -> Result<Option<FileEntry>> {
        let result = self.conn.lock().unwrap().query_row(
            "SELECT file_id, path, size, mtime, atime, ctime, file_type, readonly, hidden, system,
                    hash_partial, hash_full, perceptual_hash, flags
             FROM files
             WHERE path = ?1",
            params![path.to_string_lossy()],
            |row| self.row_to_file_entry(row),
        ).optional()?;

        Ok(result)
    }

    /// Lista todos los archivos almacenados (cuidado con memoria para colecciones enormes)
    async fn list_all_files(&self) -> Result<Vec<FileEntry>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT file_id, path, size, mtime, atime, ctime, file_type, readonly, hidden, system,
                    hash_partial, hash_full, perceptual_hash, flags
             FROM files
             ORDER BY file_id",
        )?;

        let entries = stmt
            .query_map([], |row| self.row_to_file_entry(row))?
            .filter_map(|r| r.ok())
            .collect();

        Ok(entries)
    }

    /// Actualiza un archivo existente
    async fn update_file(&mut self, entry: &FileEntry) -> Result<()> {
        // INSERT OR REPLACE funciona como update
        self.insert_file(entry).await
    }

    /// Elimina un archivo de la base de datos
    async fn delete_file(&mut self, path: &Path) -> Result<()> {
        let rows = self.conn.lock().unwrap().execute(
            "DELETE FROM files WHERE path = ?1",
            params![path.to_string_lossy()],
        )?;

        if rows == 0 {
            tracing::warn!("File not found in database: {:?}", path);
        }

        Ok(())
    }

    /// Obtiene estadísticas de la base de datos
    async fn stats(&self) -> Result<DatabaseStats> {
        let conn = self.conn.lock().unwrap();

        let total_files: u64 = conn
            .query_row("SELECT COUNT(*) FROM files", [], |row| row.get(0))
            .unwrap_or(0);

        let total_size: i64 = conn
            .query_row("SELECT COALESCE(SUM(size), 0) FROM files", [], |row| {
                row.get(0)
            })
            .unwrap_or(0);

        let files_with_partial_hash: u64 = conn
            .query_row(
                "SELECT COUNT(*) FROM files WHERE hash_partial IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);

        let files_with_full_hash: u64 = conn
            .query_row(
                "SELECT COUNT(*) FROM files WHERE hash_full IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0);

        // Tamaño de la base de datos en disco
        let db_size: i64 = conn
            .query_row("PRAGMA page_count", [], |row| row.get::<_, i64>(0))
            .unwrap_or(0)
            * conn
                .query_row("PRAGMA page_size", [], |row| row.get::<_, i64>(0))
                .unwrap_or(4096);

        Ok(DatabaseStats {
            total_files,
            total_size: total_size as u64,
            files_with_partial_hash,
            files_with_full_hash,
            database_size_bytes: db_size as u64,
        })
    }

    /// Vacía toda la base de datos
    async fn clear(&mut self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM files", [])?;
        conn.execute("DELETE FROM duplicate_groups", [])?;
        conn.execute("DELETE FROM duplicate_group_members", [])?;
        conn.execute("VACUUM", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use limpiador_core::{FileFlags, FilePermissions};
    use std::io::Write;
    use tempfile::NamedTempFile;

    fn create_test_entry(id: u64, path: &str, size: u64) -> FileEntry {
        FileEntry {
            id: FileId(id),
            path: FilePath::new(PathBuf::from(path)),
            metadata: FileMetadata {
                size: FileSize(size),
                modified_time: Timestamp(1000000),
                accessed_time: Some(Timestamp(1000000)),
                created_time: Some(Timestamp(1000000)),
                file_type: FileType::Regular,
                permissions: FilePermissions {
                    readonly: false,
                    hidden: false,
                    system: false,
                },
            },
            hash_partial: None,
            hash_full: None,
            perceptual_hash: None,
            flags: FileFlags::default(),
        }
    }

    #[tokio::test]
    async fn test_insert_and_find() {
        let mut db = SqliteDatabase::in_memory().unwrap();

        let entry = create_test_entry(1, "/test/file.txt", 1024);
        db.insert_file(&entry).await.unwrap();

        let found = db.find_by_path(Path::new("/test/file.txt")).await.unwrap();
        assert!(found.is_some());

        let found_entry = found.unwrap();
        assert_eq!(found_entry.id.0, 1);
        assert_eq!(found_entry.metadata.size.0, 1024);
    }

    #[tokio::test]
    async fn test_batch_insert() {
        let mut db = SqliteDatabase::in_memory().unwrap();

        let entries: Vec<_> = (0..1000)
            .map(|i| create_test_entry(i, &format!("/test/file{}.txt", i), i * 100))
            .collect();

        db.insert_files_batch(&entries).await.unwrap();

        let stats = db.stats().await.unwrap();
        assert_eq!(stats.total_files, 1000);
    }

    #[tokio::test]
    async fn test_find_by_size() {
        let mut db = SqliteDatabase::in_memory().unwrap();

        db.insert_file(&create_test_entry(1, "/test/a.txt", 1000))
            .await
            .unwrap();
        db.insert_file(&create_test_entry(2, "/test/b.txt", 1000))
            .await
            .unwrap();
        db.insert_file(&create_test_entry(3, "/test/c.txt", 2000))
            .await
            .unwrap();

        let same_size = db.find_by_size(1000).await.unwrap();
        assert_eq!(same_size.len(), 2);
    }

    #[tokio::test]
    async fn test_delete() {
        let mut db = SqliteDatabase::in_memory().unwrap();

        let entry = create_test_entry(1, "/test/file.txt", 1024);
        db.insert_file(&entry).await.unwrap();

        db.delete_file(Path::new("/test/file.txt")).await.unwrap();

        let found = db.find_by_path(Path::new("/test/file.txt")).await.unwrap();
        assert!(found.is_none());
    }

    #[tokio::test]
    async fn test_stats() {
        let mut db = SqliteDatabase::in_memory().unwrap();

        let entries: Vec<_> = (0..10)
            .map(|i| create_test_entry(i, &format!("/test/{}.txt", i), 100))
            .collect();

        db.insert_files_batch(&entries).await.unwrap();

        let stats = db.stats().await.unwrap();
        assert_eq!(stats.total_files, 10);
        assert_eq!(stats.total_size, 1000);
    }
}
