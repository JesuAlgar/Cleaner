/*!
# Exact Duplicate Finder

Búsqueda de duplicados exactos con pipeline optimizado de tres fases:
1. Agrupar por tamaño (O(n))
2. Hash parcial para filtrado rápido (O(n))
3. Hash completo solo para candidatos (O(k) donde k << n)

Usa DashMap para concurrencia sin locks y Bloom filter para evitar recálculos.
*/

use crate::{bloom::BloomFilter, create_duplicate_group, DuplicateFinder};
use limpiador_core::{types::DuplicateGroup, FileEntry, FileType, HashDigest, Result};
use limpiador_indexer::{hasher::ParallelHasher, HashOptions};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Configuración para el buscador de duplicados
#[derive(Debug, Clone)]
pub struct DuplicateFinderConfig {
    /// Calcular hash parcial si no existe
    pub compute_partial_hash: bool,
    /// Tamaño mínimo de archivo para considerar (bytes)
    pub min_file_size: u64,
    /// Ignorar archivos del sistema
    pub skip_system_files: bool,
    /// Usar Bloom filter para optimización
    pub use_bloom_filter: bool,
}

impl Default for DuplicateFinderConfig {
    fn default() -> Self {
        Self {
            compute_partial_hash: true,
            min_file_size: 1, // 1 byte mínimo
            skip_system_files: true,
            use_bloom_filter: true,
        }
    }
}

pub struct ExactDuplicateFinder {
    parallel_hasher: Arc<ParallelHasher>,
    config: DuplicateFinderConfig,
    bloom_filter: Arc<Mutex<BloomFilter>>,
}

impl ExactDuplicateFinder {
    pub fn new() -> Self {
        Self::with_config(DuplicateFinderConfig::default())
    }

    pub fn with_config(config: DuplicateFinderConfig) -> Self {
        let hash_options = HashOptions::default();
        Self {
            parallel_hasher: Arc::new(ParallelHasher::new(hash_options)),
            config,
            bloom_filter: Arc::new(Mutex::new(BloomFilter::new())),
        }
    }

    /// Fase 1: Agrupa archivos por tamaño (candidatos a duplicados)
    fn group_by_size(&self, files: Vec<FileEntry>) -> HashMap<u64, Vec<FileEntry>> {
        let mut groups: HashMap<u64, Vec<FileEntry>> = HashMap::new();

        for file in files {
            // Filtrar archivos muy pequeños si está configurado
            if file.metadata.size.0 < self.config.min_file_size {
                continue;
            }

            // Filtrar archivos del sistema si está configurado
            if self.config.skip_system_files && file.metadata.permissions.system {
                continue;
            }

            // Solo archivos regulares
            if !matches!(file.metadata.file_type, FileType::Regular) {
                continue;
            }

            groups
                .entry(file.metadata.size.0)
                .or_insert_with(Vec::new)
                .push(file);
        }

        // Filtrar grupos con un solo archivo (no pueden ser duplicados)
        groups.retain(|_, v| v.len() > 1);

        tracing::debug!(
            "Grouped {} files into {} size groups",
            groups.values().map(|v| v.len()).sum::<usize>(),
            groups.len()
        );

        groups
    }

    /// Fase 2: Calcula hash parcial para candidatos y los agrupa
    fn compute_and_group_partial_hashes(
        &self,
        mut files: Vec<FileEntry>,
    ) -> Result<HashMap<Vec<u8>, Vec<FileEntry>>> {
        // Separar archivos con y sin hash parcial
        let (with_hash, without_hash): (Vec<_>, Vec<_>) =
            files.drain(..).partition(|f| f.hash_partial.is_some());

        let mut all_files = with_hash;

        // Calcular hashes parciales para los que no tienen
        if !without_hash.is_empty() && self.config.compute_partial_hash {
            tracing::debug!("Computing partial hashes for {} files", without_hash.len());

            let paths: Vec<&Path> = without_hash.iter().map(|f| f.path.as_path()).collect();

            let hashes = self.parallel_hasher.hash_partial_batch(&paths);

            // Actualizar entradas con los hashes calculados
            for (mut entry, hash_result) in without_hash.into_iter().zip(hashes.into_iter()) {
                if let Ok(hash) = hash_result {
                    entry.hash_partial = Some(hash);
                    all_files.push(entry);
                } else {
                    tracing::warn!("Failed to compute partial hash for {:?}", entry.path);
                }
            }
        }

        // Agrupar por hash parcial
        let mut groups: HashMap<Vec<u8>, Vec<FileEntry>> = HashMap::new();

        for file in all_files {
            if let Some(hash) = &file.hash_partial {
                let hash_bytes = Self::hash_to_bytes(hash);

                groups.entry(hash_bytes).or_insert_with(Vec::new).push(file);
            }
        }

        // Filtrar grupos con un solo archivo
        groups.retain(|_, v| v.len() > 1);

        tracing::debug!("Created {} partial hash groups", groups.len());

        Ok(groups)
    }

    /// Fase 3: Verifica duplicados exactos con hash completo
    async fn verify_exact_duplicates(
        &self,
        candidates: Vec<FileEntry>,
    ) -> Result<Vec<DuplicateGroup>> {
        if candidates.len() < 2 {
            return Ok(Vec::new());
        }

        let mut with_hash = Vec::with_capacity(candidates.len());
        let mut without_hash = Vec::new();

        for entry in candidates {
            if entry.hash_full.is_some() {
                with_hash.push(entry);
            } else {
                without_hash.push(entry);
            }
        }

        if !without_hash.is_empty() {
            let paths: Vec<&Path> = without_hash.iter().map(|f| f.path.as_path()).collect();
            let hashes = self.parallel_hasher.hash_full_batch(&paths);

            for (mut entry, hash_result) in without_hash.into_iter().zip(hashes.into_iter()) {
                match hash_result {
                    Ok(hash) => {
                        entry.hash_full = Some(hash);
                        with_hash.push(entry);
                    }
                    Err(err) => {
                        tracing::warn!("Failed to hash {:?}: {}", entry.path, err);
                    }
                }
            }
        }

        let mut groups: HashMap<Vec<u8>, Vec<FileEntry>> = HashMap::new();
        {
            let mut bloom_guard = if self.config.use_bloom_filter {
                Some(self.bloom_filter.lock().unwrap())
            } else {
                None
            };

            for entry in with_hash.into_iter() {
                if let Some(hash) = &entry.hash_full {
                    let hash_bytes = Self::hash_to_bytes(hash);
                    if let Some(ref mut bloom) = bloom_guard {
                        bloom.insert(&hash_bytes);
                    }
                    groups
                        .entry(hash_bytes)
                        .or_insert_with(Vec::new)
                        .push(entry);
                }
            }
        }

        let mut duplicate_groups = Vec::new();

        for files in groups.into_values() {
            if files.len() > 1 {
                let unique_files = Self::filter_hardlinks(&files);

                if unique_files.len() > 1 {
                    duplicate_groups.push(create_duplicate_group(unique_files, true));
                }
            }
        }

        tracing::debug!("Found {} exact duplicate groups", duplicate_groups.len());

        Ok(duplicate_groups)
    }

    /// Filtra hardlinks del grupo (mismo inode = mismo archivo físico)
    fn filter_hardlinks(files: &[FileEntry]) -> Vec<FileEntry> {
        let mut seen_ids = HashSet::new();
        let mut unique = Vec::new();

        for file in files {
            if seen_ids.insert(file.id.0) {
                unique.push(file.clone());
            }
        }

        unique
    }

    /// Convierte HashDigest a bytes
    fn hash_to_bytes(hash: &HashDigest) -> Vec<u8> {
        match hash {
            HashDigest::Blake3(bytes) | HashDigest::Sha256(bytes) => bytes.to_vec(),
            HashDigest::Partial { bytes, .. } => bytes.clone(),
        }
    }

    /// Calcula estadísticas de los grupos encontrados
    pub fn calculate_stats(&self, groups: &[DuplicateGroup]) -> DuplicateStats {
        let total_groups = groups.len();
        let total_duplicates: usize = groups.iter().map(|g| g.files.len()).sum();
        let total_wasted_space: u64 = groups.iter().map(|g| g.potential_savings.0).sum();

        let largest_group_size = groups.iter().map(|g| g.files.len()).max().unwrap_or(0);

        DuplicateStats {
            total_groups,
            total_duplicates,
            total_wasted_space,
            largest_group_size,
        }
    }
}

/// Estadísticas de duplicados encontrados
#[derive(Debug, Clone)]
pub struct DuplicateStats {
    pub total_groups: usize,
    pub total_duplicates: usize,
    pub total_wasted_space: u64,
    pub largest_group_size: usize,
}

impl Default for ExactDuplicateFinder {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl DuplicateFinder for ExactDuplicateFinder {
    /// Encuentra todos los duplicados exactos en una lista de archivos
    async fn find_duplicates(&self, files: Vec<FileEntry>) -> Result<Vec<DuplicateGroup>> {
        let start = std::time::Instant::now();
        let total_files = files.len();

        tracing::info!("Finding exact duplicates for {} files", total_files);

        // Fase 1: Agrupar por tamaño (O(n))
        let size_groups = self.group_by_size(files);
        tracing::info!("Phase 1: Found {} size groups", size_groups.len());

        if size_groups.is_empty() {
            tracing::info!("No potential duplicates found (no size matches)");
            return Ok(Vec::new());
        }

        let mut all_duplicates = Vec::new();
        let mut total_candidates = 0;

        // Fase 2 y 3: Hash parcial y completo
        for (_size, group) in size_groups {
            total_candidates += group.len();

            // Fase 2: Hash parcial
            let partial_groups = self.compute_and_group_partial_hashes(group)?;

            if partial_groups.is_empty() {
                continue;
            }

            tracing::debug!(
                "Phase 2: Found {} partial hash groups",
                partial_groups.len()
            );

            // Fase 3: Hash completo (solo para candidatos reales)
            for (_hash, candidates) in partial_groups {
                let duplicates = self.verify_exact_duplicates(candidates).await?;
                all_duplicates.extend(duplicates);
            }
        }

        let elapsed = start.elapsed();
        let stats = self.calculate_stats(&all_duplicates);

        tracing::info!(
            "Found {} duplicate groups ({} files) in {:?}. Wasted space: {} bytes. Checked {} candidates from {} total files.",
            stats.total_groups,
            stats.total_duplicates,
            elapsed,
            stats.total_wasted_space,
            total_candidates,
            total_files
        );

        Ok(all_duplicates)
    }

    /// Búsqueda incremental: encuentra duplicados entre archivos nuevos y existentes
    async fn find_duplicates_incremental(
        &self,
        new_files: Vec<FileEntry>,
        existing: &[FileEntry],
    ) -> Result<Vec<DuplicateGroup>> {
        tracing::info!(
            "Incremental search: {} new files, {} existing files",
            new_files.len(),
            existing.len()
        );

        // Combinar todos los archivos
        let mut all_files = existing.to_vec();
        all_files.extend(new_files);

        // Buscar en el conjunto completo
        self.find_duplicates(all_files).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use limpiador_core::{
        FileFlags, FileId, FileMetadata, FilePath, FilePermissions, FileSize, Timestamp,
    };
    use std::fs::File;
    use std::io::Write;
    use std::path::PathBuf;
    use tempfile::TempDir;

    fn create_test_file_entry(id: u64, path: &str, size: u64) -> FileEntry {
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
    async fn test_no_duplicates() {
        let finder = ExactDuplicateFinder::new();

        let files = vec![
            create_test_file_entry(1, "/test/a.txt", 100),
            create_test_file_entry(2, "/test/b.txt", 200),
            create_test_file_entry(3, "/test/c.txt", 300),
        ];

        let duplicates = finder.find_duplicates(files).await.unwrap();
        assert_eq!(duplicates.len(), 0);
    }

    #[tokio::test]
    async fn test_find_duplicates_with_real_files() {
        let temp_dir = TempDir::new().unwrap();
        let finder = ExactDuplicateFinder::new();

        // Crear archivos reales con mismo contenido
        let content = b"This is duplicate content";

        let file1_path = temp_dir.path().join("file1.txt");
        let file2_path = temp_dir.path().join("file2.txt");
        let file3_path = temp_dir.path().join("different.txt");

        File::create(&file1_path)
            .unwrap()
            .write_all(content)
            .unwrap();
        File::create(&file2_path)
            .unwrap()
            .write_all(content)
            .unwrap();
        File::create(&file3_path)
            .unwrap()
            .write_all(b"Different content")
            .unwrap();

        let mut entry1 =
            create_test_file_entry(1, file1_path.to_str().unwrap(), content.len() as u64);
        let mut entry2 =
            create_test_file_entry(2, file2_path.to_str().unwrap(), content.len() as u64);
        let entry3 = create_test_file_entry(3, file3_path.to_str().unwrap(), 17);

        entry1.path = FilePath::new(file1_path.clone());
        entry2.path = FilePath::new(file2_path.clone());
        entry3.path = FilePath::new(file3_path.clone());

        let files = vec![entry1, entry2, entry3];

        let duplicates = finder.find_duplicates(files).await.unwrap();

        // Debe encontrar un grupo de 2 archivos duplicados
        assert_eq!(duplicates.len(), 1);
        assert_eq!(duplicates[0].files.len(), 2);
    }

    #[tokio::test]
    async fn test_filter_hardlinks() {
        let file1 = create_test_file_entry(1, "/test/a.txt", 100);
        let file2 = create_test_file_entry(1, "/test/hardlink.txt", 100); // Mismo ID
        let file3 = create_test_file_entry(2, "/test/b.txt", 100);

        let files = vec![file1, file2, file3];
        let unique = ExactDuplicateFinder::filter_hardlinks(&files);

        // Solo 2 archivos únicos (hardlink filtrado)
        assert_eq!(unique.len(), 2);
    }

    #[tokio::test]
    async fn test_calculate_stats() {
        let finder = ExactDuplicateFinder::new();

        let group1 = DuplicateGroup {
            id: uuid::Uuid::new_v4(),
            files: vec![
                create_test_file_entry(1, "/a.txt", 1000),
                create_test_file_entry(2, "/b.txt", 1000),
            ],
            total_size: limpiador_core::FileSize(2000),
            potential_savings: limpiador_core::FileSize(1000),
            similarity: limpiador_core::Similarity::Exact,
        };

        let group2 = DuplicateGroup {
            id: uuid::Uuid::new_v4(),
            files: vec![
                create_test_file_entry(3, "/c.txt", 500),
                create_test_file_entry(4, "/d.txt", 500),
                create_test_file_entry(5, "/e.txt", 500),
            ],
            total_size: limpiador_core::FileSize(1500),
            potential_savings: limpiador_core::FileSize(1000),
            similarity: limpiador_core::Similarity::Exact,
        };

        let groups = vec![group1, group2];
        let stats = finder.calculate_stats(&groups);

        assert_eq!(stats.total_groups, 2);
        assert_eq!(stats.total_duplicates, 5);
        assert_eq!(stats.total_wasted_space, 2000);
        assert_eq!(stats.largest_group_size, 3);
    }
}
