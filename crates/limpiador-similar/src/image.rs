/*!
# Image Similarity

Detección de imágenes similares usando hashing perceptual.
*/

use crate::SimilarityFinder;
use img_hash::{image, HashAlg, HasherConfig};
use limpiador_core::{
    types::{DuplicateGroup, PerceptualHash, PerceptualHashAlgorithm, Similarity},
    FileEntry, Result,
};
use std::collections::HashMap;
use std::panic;
use uuid::Uuid;

pub struct ImageSimilarityFinder {
    algorithm: HashAlg,
}

impl ImageSimilarityFinder {
    pub fn new() -> Self {
        Self {
            algorithm: HashAlg::Gradient, // Similar a pHash
        }
    }

    /// Calcula hash perceptual de una imagen
    fn compute_perceptual_hash(&self, path: &std::path::Path) -> Result<PerceptualHash> {
        // Usar catch_unwind para capturar panics que puedan ocurrir
        // en el procesamiento de imágenes corruptas o no soportadas
        let result = panic::catch_unwind(panic::AssertUnwindSafe(|| {
            // Intentar abrir la imagen
            let img = image::open(path)?;

            // Crear hasher y calcular hash
            let hasher = HasherConfig::new()
                .hash_alg(self.algorithm)
                .hash_size(8, 8)
                .to_hasher();

            let hash = hasher.hash_image(&img);
            let bytes = hash.as_bytes().to_vec();

            Ok::<PerceptualHash, image::ImageError>(PerceptualHash {
                algorithm: PerceptualHashAlgorithm::PHash,
                hash: bytes,
                distance_threshold: 10.0,
            })
        }));

        match result {
            Ok(Ok(hash)) => Ok(hash),
            Ok(Err(e)) => Err(limpiador_core::Error::Other(format!(
                "Error procesando imagen: {}",
                e
            ))),
            Err(_) => Err(limpiador_core::Error::Other(format!(
                "Panic procesando imagen: {:?}",
                path
            ))),
        }
    }

    /// Calcula similitud entre dos hashes
    fn calculate_similarity(&self, hash1: &[u8], hash2: &[u8]) -> f32 {
        limpiador_core::utils::hamming_similarity(hash1, hash2)
    }
}

impl Default for ImageSimilarityFinder {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl SimilarityFinder for ImageSimilarityFinder {
    async fn find_similar(
        &self,
        files: Vec<FileEntry>,
        threshold: f32,
    ) -> Result<Vec<DuplicateGroup>> {
        tracing::info!("Finding similar images for {} files", files.len());

        // Calcular hashes perceptuales
        let mut hashed_files: Vec<(FileEntry, PerceptualHash)> = Vec::new();
        let mut skipped = 0;
        let mut processed = 0;

        for file in files {
            match self.compute_perceptual_hash(file.path.as_path()) {
                Ok(hash) => {
                    hashed_files.push((file, hash));
                    processed += 1;
                }
                Err(e) => {
                    tracing::warn!("Skipping file {:?}: {}", file.path, e);
                    skipped += 1;
                }
            }
        }

        tracing::info!(
            "Processed {} images, skipped {} (errors or unsupported formats)",
            processed,
            skipped
        );

        // Agrupar por similitud
        let mut groups: HashMap<usize, Vec<FileEntry>> = HashMap::new();
        let mut group_id = 0;
        let mut assigned = vec![false; hashed_files.len()];

        for i in 0..hashed_files.len() {
            if assigned[i] {
                continue;
            }

            let mut current_group = vec![hashed_files[i].0.clone()];
            assigned[i] = true;

            for j in (i + 1)..hashed_files.len() {
                if assigned[j] {
                    continue;
                }

                let similarity =
                    self.calculate_similarity(&hashed_files[i].1.hash, &hashed_files[j].1.hash);

                if similarity >= threshold {
                    current_group.push(hashed_files[j].0.clone());
                    assigned[j] = true;
                }
            }

            if current_group.len() > 1 {
                groups.insert(group_id, current_group);
                group_id += 1;
            }
        }

        // Crear DuplicateGroups
        let mut result = Vec::new();

        for (_, files) in groups {
            let total_size: u64 = files.iter().map(|f| f.metadata.size.0).sum();
            let potential_savings = if files.len() > 1 {
                total_size - files[0].metadata.size.0
            } else {
                0
            };

            result.push(DuplicateGroup {
                id: Uuid::new_v4(),
                files,
                total_size: limpiador_core::FileSize(total_size),
                potential_savings: limpiador_core::FileSize(potential_savings),
                similarity: Similarity::from_percentage(threshold),
            });
        }

        tracing::info!("Found {} similar image groups", result.len());
        Ok(result)
    }
}
