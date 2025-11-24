/*!
# Limpiador Similar

Detección de duplicados y archivos similares combinando hashing perceptual
con técnicas avanzadas de análisis de señal y contenido.

## Tipos soportados

- **Imágenes**: pHash, aHash, dHash, Blockhash
- **Videos**: Keyframes, metadatos y audio fingerprinting
- **Documentos**: SimHash/MinHash, TF logarítmico y LSH

## Algoritmo

1. Calcular representaciones perceptuales de cada archivo
2. Comparar usando distancias especializadas
3. Agrupar por umbral de similitud
4. Aplicar clustering jerárquico para grupos grandes
*/

pub mod document;
pub mod image;
#[cfg(feature = "video-similarity")]
pub mod video;

use limpiador_core::{types::DuplicateGroup, FileEntry, Result};

pub use document::DocumentSimilarityFinder;
pub use image::ImageSimilarityFinder;
#[cfg(feature = "video-similarity")]
pub use video::VideoSimilarityFinder;

/// Trait común para detectores de similitud.
#[async_trait::async_trait]
pub trait SimilarityFinder: Send + Sync {
    /// Encuentra archivos similares con un umbral (0.0-1.0).
    async fn find_similar(
        &self,
        files: Vec<FileEntry>,
        threshold: f32,
    ) -> Result<Vec<DuplicateGroup>>;
}
