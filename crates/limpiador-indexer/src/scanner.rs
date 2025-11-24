/*!
# Scanner

Escáner de sistema de archivos optimizado para rendimiento máximo.
Soporta escaneo paralelo, ordenamiento por inode, y extracción completa de metadata.
*/

use limpiador_core::{
    types::{
        FileFlags, FileId, FileMetadata, FilePath, FilePermissions, FileSize, FileType, Timestamp,
    },
    Error, FileEntry, Result,
};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use walkdir::WalkDir;

pub struct Scanner {
    follow_symlinks: bool,
    max_depth: Option<usize>,
    parallel: bool,
    sort_by_inode: bool,
    protected_paths: Arc<Vec<PathBuf>>,
}

impl Scanner {
    pub fn new() -> Self {
        Self {
            follow_symlinks: false,
            max_depth: None,
            parallel: true,
            sort_by_inode: true,
            protected_paths: Arc::new(Vec::new()),
        }
    }

    pub fn with_symlinks(mut self, follow: bool) -> Self {
        self.follow_symlinks = follow;
        self
    }

    pub fn with_max_depth(mut self, depth: usize) -> Self {
        self.max_depth = Some(depth);
        self
    }

    pub fn with_parallel(mut self, parallel: bool) -> Self {
        self.parallel = parallel;
        self
    }

    pub fn with_protected_paths(mut self, paths: Vec<PathBuf>) -> Self {
        self.protected_paths = Arc::new(paths);
        self
    }

    /// Escanea un directorio y retorna todas las entradas
    /// Optimizado con procesamiento paralelo y ordenamiento por inode
    pub fn scan(&self, root: &Path) -> Result<Vec<FileEntry>> {
        // Verificar que la ruta existe
        if !root.exists() {
            return Err(Error::FileNotFound {
                path: root.to_path_buf(),
            });
        }

        // Configurar walker con opciones
        let mut walker = WalkDir::new(root)
            .follow_links(self.follow_symlinks)
            .same_file_system(true); // No cruzar puntos de montaje

        if let Some(depth) = self.max_depth {
            walker = walker.max_depth(depth);
        }

        // Recolectar todas las entradas de walkdir primero
        let walkdir_entries: Vec<_> = walker
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| {
                // Filtrar directorios protegidos
                let path = e.path();
                !self.is_protected_path(path)
            })
            .collect();

        tracing::info!("Found {} entries to process", walkdir_entries.len());

        // Procesar entradas en paralelo si está habilitado
        let entries: Vec<FileEntry> = if self.parallel {
            walkdir_entries
                .par_iter()
                .filter_map(|entry| self.process_entry(entry).ok())
                .collect()
        } else {
            walkdir_entries
                .iter()
                .filter_map(|entry| self.process_entry(entry).ok())
                .collect()
        };

        // Ordenar por inode para I/O secuencial
        let mut sorted_entries = entries;
        if self.sort_by_inode {
            sorted_entries.sort_by_key(|e| e.id.0);
            tracing::debug!("Sorted {} entries by inode", sorted_entries.len());
        }

        Ok(sorted_entries)
    }

    /// Escanea solo archivos regulares (ignora directorios)
    pub fn scan_files_only(&self, root: &Path) -> Result<Vec<FileEntry>> {
        let all_entries = self.scan(root)?;
        Ok(all_entries
            .into_iter()
            .filter(|e| matches!(e.metadata.file_type, FileType::Regular))
            .collect())
    }

    /// Escanea y agrupa archivos por tamaño (útil para detección de duplicados)
    pub fn scan_and_group_by_size(&self, root: &Path) -> Result<HashMap<u64, Vec<FileEntry>>> {
        let entries = self.scan_files_only(root)?;
        let mut groups: HashMap<u64, Vec<FileEntry>> = HashMap::new();

        for entry in entries {
            groups
                .entry(entry.metadata.size.0)
                .or_insert_with(Vec::new)
                .push(entry);
        }

        // Filtrar grupos con un solo archivo (no pueden ser duplicados)
        groups.retain(|_, v| v.len() > 1);

        tracing::info!(
            "Grouped into {} size groups with potential duplicates",
            groups.len()
        );

        Ok(groups)
    }

    /// Procesa una entrada de walkdir y la convierte en FileEntry
    fn process_entry(&self, entry: &walkdir::DirEntry) -> Result<FileEntry> {
        let path = entry.path();

        // Obtener metadata del archivo
        let metadata = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) => {
                tracing::warn!("Failed to get metadata for {:?}: {}", path, e);
                return Err(Error::Io { source: e });
            }
        };

        let file_id = self.get_file_id(path, &metadata)?;
        let file_type = self.determine_file_type(path, &metadata)?;
        let permissions = self.extract_permissions(&metadata);

        let file_metadata = FileMetadata {
            size: FileSize(metadata.len()),
            modified_time: Timestamp(
                metadata
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0),
            ),
            accessed_time: metadata
                .accessed()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| Timestamp(d.as_secs() as i64)),
            created_time: metadata
                .created()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| Timestamp(d.as_secs() as i64)),
            file_type,
            permissions,
        };

        Ok(FileEntry {
            id: file_id,
            path: FilePath::new(path.to_path_buf()),
            metadata: file_metadata,
            hash_partial: None,
            hash_full: None,
            perceptual_hash: None,
            flags: FileFlags::default(),
        })
    }

    /// Verifica si un path está en la lista de protegidos
    fn is_protected_path(&self, path: &Path) -> bool {
        self.protected_paths
            .iter()
            .any(|protected| path.starts_with(protected))
    }

    /// Obtiene el file ID (inode en Unix, file-id en Windows)
    #[cfg(unix)]
    fn get_file_id(&self, _path: &Path, metadata: &fs::Metadata) -> Result<FileId> {
        use std::os::unix::fs::MetadataExt;
        // En Unix, el inode es único dentro del filesystem
        Ok(FileId(metadata.ino()))
    }

    #[cfg(windows)]
    fn get_file_id(&self, path: &Path, _metadata: &fs::Metadata) -> Result<FileId> {
        use std::fs::File;
        use std::os::windows::io::AsRawHandle;

        // En Windows necesitamos GetFileInformationByHandle para obtener el file index
        let file = File::open(path)?;
        let handle = file.as_raw_handle();

        // Usar la API de Windows para obtener información del archivo
        let file_index = unsafe {
            let mut info: windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION =
                std::mem::zeroed();

            let result = windows::Win32::Storage::FileSystem::GetFileInformationByHandle(
                windows::Win32::Foundation::HANDLE(handle as isize),
                &mut info,
            );

            if result.is_ok() {
                // Combinar nFileIndexHigh y nFileIndexLow en un u64
                ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64)
            } else {
                // Fallback: usar hash del path
                use std::collections::hash_map::DefaultHasher;
                use std::hash::{Hash, Hasher};
                let mut hasher = DefaultHasher::new();
                path.hash(&mut hasher);
                hasher.finish()
            }
        };

        Ok(FileId(file_index))
    }

    #[cfg(not(any(unix, windows)))]
    fn get_file_id(&self, path: &Path, _metadata: &fs::Metadata) -> Result<FileId> {
        // Fallback para otras plataformas: usar hash del path
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        path.hash(&mut hasher);
        Ok(FileId(hasher.finish()))
    }

    /// Determina el tipo de archivo y detecta hardlinks
    fn determine_file_type(&self, _path: &Path, metadata: &fs::Metadata) -> Result<FileType> {
        if metadata.is_symlink() {
            return Ok(FileType::Symlink);
        }

        if metadata.is_dir() {
            return Ok(FileType::Directory);
        }

        // Detectar hardlinks verificando si el número de links es > 1
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if metadata.nlink() > 1 {
                // Es un hardlink, obtener el inode original
                let original_id = FileId(metadata.ino());
                return Ok(FileType::Hardlink {
                    original: original_id,
                });
            }
        }

        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            // En Windows los hardlinks también tienen nlink > 1
            // Aunque la API es diferente, el concepto es el mismo
            if metadata.file_attributes() & 0x400 != 0 { // FILE_ATTRIBUTE_REPARSE_POINT
                 // Puede ser un hardlink, pero requiere más verificación
                 // Por simplicidad, lo tratamos como regular
            }
        }

        Ok(FileType::Regular)
    }

    /// Extrae permisos completos del archivo
    #[cfg(unix)]
    fn extract_permissions(&self, metadata: &fs::Metadata) -> FilePermissions {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode();

        FilePermissions {
            readonly: mode & 0o200 == 0, // Sin permiso de escritura del owner
            hidden: false,               // Unix no tiene concepto de archivos ocultos en metadata
            system: mode & 0o4000 != 0,  // SUID bit podría considerarse "system"
        }
    }

    #[cfg(windows)]
    fn extract_permissions(&self, metadata: &fs::Metadata) -> FilePermissions {
        use std::os::windows::fs::MetadataExt;
        let attrs = metadata.file_attributes();

        FilePermissions {
            readonly: metadata.permissions().readonly(),
            hidden: attrs & 0x2 != 0, // FILE_ATTRIBUTE_HIDDEN
            system: attrs & 0x4 != 0, // FILE_ATTRIBUTE_SYSTEM
        }
    }

    #[cfg(not(any(unix, windows)))]
    fn extract_permissions(&self, metadata: &fs::Metadata) -> FilePermissions {
        FilePermissions {
            readonly: metadata.permissions().readonly(),
            hidden: false,
            system: false,
        }
    }
}

impl Default for Scanner {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::Write;
    use tempfile::TempDir;

    #[test]
    fn test_scan_empty_directory() {
        let temp_dir = TempDir::new().unwrap();
        let scanner = Scanner::new();
        let entries = scanner.scan(temp_dir.path()).unwrap();

        // Solo debe contener el directorio raíz
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn test_scan_with_files() {
        let temp_dir = TempDir::new().unwrap();

        // Crear algunos archivos de prueba
        let file1 = temp_dir.path().join("file1.txt");
        let file2 = temp_dir.path().join("file2.txt");

        File::create(&file1).unwrap().write_all(b"test1").unwrap();
        File::create(&file2).unwrap().write_all(b"test2").unwrap();

        let scanner = Scanner::new();
        let entries = scanner.scan(temp_dir.path()).unwrap();

        // Directorio + 2 archivos
        assert!(entries.len() >= 2);
    }

    #[test]
    fn test_scan_files_only() {
        let temp_dir = TempDir::new().unwrap();

        File::create(temp_dir.path().join("file1.txt")).unwrap();
        fs::create_dir(temp_dir.path().join("subdir")).unwrap();

        let scanner = Scanner::new();
        let entries = scanner.scan_files_only(temp_dir.path()).unwrap();

        // Solo el archivo, no el subdirectorio
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn test_protected_paths() {
        let temp_dir = TempDir::new().unwrap();
        let protected = temp_dir.path().join("protected");
        fs::create_dir(&protected).unwrap();
        File::create(protected.join("secret.txt")).unwrap();

        let scanner = Scanner::new().with_protected_paths(vec![protected.clone()]);

        let entries = scanner.scan(temp_dir.path()).unwrap();

        // No debe incluir archivos del directorio protegido
        assert!(!entries
            .iter()
            .any(|e| e.path.as_path().starts_with(&protected)));
    }
}
