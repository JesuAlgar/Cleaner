/*!
# Limpiador Security

Sistema de cuarentena y protecciones de seguridad.

## Características

- **Cuarentena**: Mover archivos a zona segura antes de borrar
- **Verificación de integridad**: Checksums antes y después
- **Auto-purga**: Limpieza automática tras N días
- **Deshacer**: Restaurar archivos en 1 clic
- **Protección del sistema**: Listas negras de rutas críticas
*/

use chrono::{DateTime, Utc};
use limpiador_core::{Error, FileEntry, HashDigest, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

/// Entrada en cuarentena
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuarantineEntry {
    pub id: Uuid,
    pub original_path: PathBuf,
    pub quarantine_path: PathBuf,
    pub size: u64,
    pub hash: HashDigest,
    pub quarantined_at: DateTime<Utc>,
    pub reason: String,
}

/// Gestor de cuarentena
pub struct QuarantineManager {
    quarantine_dir: PathBuf,
    auto_purge_days: u32,
}

impl QuarantineManager {
    pub fn new(quarantine_dir: PathBuf, auto_purge_days: u32) -> Self {
        Self {
            quarantine_dir,
            auto_purge_days,
        }
    }

    /// Mueve un archivo a cuarentena
    pub async fn quarantine(&self, file: &FileEntry, reason: String) -> Result<QuarantineEntry> {
        let id = Uuid::new_v4();
        let quarantine_path = self.quarantine_dir.join(id.to_string());

        // Crear directorio de cuarentena si no existe
        std::fs::create_dir_all(&self.quarantine_dir)?;

        // Copiar archivo
        std::fs::copy(file.path.as_path(), &quarantine_path)?;

        // Verificar integridad
        let hasher = limpiador_indexer::Hasher::default();
        let hash = hasher.hash_full(file.path.as_path())?;
        let hash_quarantine = hasher.hash_full(&quarantine_path)?;

        if hash != hash_quarantine {
            std::fs::remove_file(&quarantine_path)?;
            return Err(Error::IntegrityCheckFailed {
                expected: hash.as_hex(),
                actual: hash_quarantine.as_hex(),
            });
        }

        let entry = QuarantineEntry {
            id,
            original_path: file.path.to_path_buf(),
            quarantine_path,
            size: file.metadata.size.0,
            hash,
            quarantined_at: Utc::now(),
            reason,
        };

        // Guardar metadata
        self.save_metadata(&entry)?;

        Ok(entry)
    }

    /// Restaura un archivo desde cuarentena
    pub async fn restore(&self, entry: &QuarantineEntry, verify: bool) -> Result<()> {
        if verify {
            let hasher = limpiador_indexer::Hasher::default();
            let current_hash = hasher.hash_full(&entry.quarantine_path)?;

            if current_hash != entry.hash {
                return Err(Error::IntegrityCheckFailed {
                    expected: entry.hash.as_hex(),
                    actual: current_hash.as_hex(),
                });
            }
        }

        // Restaurar archivo
        if let Some(parent) = entry.original_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::copy(&entry.quarantine_path, &entry.original_path)?;
        std::fs::remove_file(&entry.quarantine_path)?;

        // Eliminar metadata
        self.delete_metadata(&entry.id)?;

        Ok(())
    }

    /// Purga entradas antiguas
    pub async fn purge_old(&self) -> Result<Vec<Uuid>> {
        let mut purged = Vec::new();
        let entries = self.list_all()?;
        let cutoff = Utc::now() - chrono::Duration::days(self.auto_purge_days as i64);

        for entry in entries {
            if entry.quarantined_at < cutoff {
                std::fs::remove_file(&entry.quarantine_path)?;
                self.delete_metadata(&entry.id)?;
                purged.push(entry.id);
            }
        }

        Ok(purged)
    }

    /// Lista todas las entradas en cuarentena
    pub fn list_all(&self) -> Result<Vec<QuarantineEntry>> {
        if !self.quarantine_dir.exists() {
            return Ok(Vec::new());
        }

        let mut entries = Vec::new();

        // Leer todos los archivos .json en el directorio de cuarentena
        if let Ok(dir_entries) = std::fs::read_dir(&self.quarantine_dir) {
            for entry in dir_entries.filter_map(|e| e.ok()) {
                let path = entry.path();

                // Solo procesar archivos .json (metadata)
                if path.extension().and_then(|e| e.to_str()) == Some("json") {
                    if let Ok(json_content) = std::fs::read_to_string(&path) {
                        if let Ok(quarantine_entry) =
                            serde_json::from_str::<QuarantineEntry>(&json_content)
                        {
                            entries.push(quarantine_entry);
                        }
                    }
                }
            }
        }

        // Ordenar por fecha (más recientes primero)
        entries.sort_by(|a, b| b.quarantined_at.cmp(&a.quarantined_at));

        Ok(entries)
    }

    fn save_metadata(&self, entry: &QuarantineEntry) -> Result<()> {
        let metadata_path = self.quarantine_dir.join(format!("{}.json", entry.id));
        let json = serde_json::to_string_pretty(entry)?;
        std::fs::write(metadata_path, json)?;
        Ok(())
    }

    fn delete_metadata(&self, id: &Uuid) -> Result<()> {
        let metadata_path = self.quarantine_dir.join(format!("{}.json", id));
        std::fs::remove_file(metadata_path)?;
        Ok(())
    }
}
