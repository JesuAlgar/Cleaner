/*!
# Limpiador Deduplication

Detección de duplicados exactos ultrarrápida.

## Estrategia

1. **Filtro por tamaño**: Agrupar archivos del mismo tamaño
2. **Hash parcial**: BLAKE3 de primeros/últimos N KB
3. **Hash completo**: Solo para candidatos con mismo hash parcial
4. **Detección de hardlinks**: Evitar falsos positivos (mismo file-id)

## Estructuras de datos

- **DashMap**: Hash table concurrente para lookups rápidos
- **Bloom filter**: "Ya-visto" para evitar recálculos
- **Cuckoo filter**: Índice de hashes parciales (borrable + rápido)
*/

pub mod bloom;
pub mod exact;

use limpiador_core::{
    types::{DuplicateGroup, Similarity},
    FileEntry, Result,
};
use uuid::Uuid;

pub use exact::ExactDuplicateFinder;

/// Trait para detectores de duplicados
#[async_trait::async_trait]
pub trait DuplicateFinder: Send + Sync {
    /// Encuentra duplicados en una lista de archivos
    async fn find_duplicates(&self, files: Vec<FileEntry>) -> Result<Vec<DuplicateGroup>>;

    /// Encuentra duplicados incrementalmente
    async fn find_duplicates_incremental(
        &self,
        new_files: Vec<FileEntry>,
        existing: &[FileEntry],
    ) -> Result<Vec<DuplicateGroup>>;
}

/// Crea grupos de duplicados
pub fn create_duplicate_group(files: Vec<FileEntry>, is_exact: bool) -> DuplicateGroup {
    let total_size = files.iter().map(|f| f.metadata.size.0).sum();
    let potential_savings = if files.len() > 1 {
        total_size - files[0].metadata.size.0
    } else {
        0
    };

    let similarity = if is_exact {
        Similarity::Exact
    } else {
        Similarity::VeryHigh(99.0)
    };

    DuplicateGroup {
        id: Uuid::new_v4(),
        files,
        total_size: limpiador_core::FileSize(total_size),
        potential_savings: limpiador_core::FileSize(potential_savings),
        similarity,
    }
}
