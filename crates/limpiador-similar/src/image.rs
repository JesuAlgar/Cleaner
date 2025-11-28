/*!
# Image Similarity

Detección de imágenes similares usando hashing perceptual.
*/

use crate::SimilarityFinder;
use blake3;
use img_hash::{image, HashAlg, HasherConfig};
use image::imageops::FilterType;
use limpiador_core::{
    types::{DuplicateGroup, PerceptualHash, PerceptualHashAlgorithm, Similarity},
    FileEntry, Result,
};
use rayon::prelude::*;
use std::collections::HashMap;
use std::fs;
use std::panic;
use std::sync::atomic::{AtomicUsize, Ordering};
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

    fn is_supported(path: &std::path::Path) -> bool {
        // Solo extensiones con soporte real en la build actual
        const EXT: &[&str] = &[
            "jpg", "jpeg", "png", "gif", "bmp", "webp", "tiff", "tif", "avif", "ico", "hdr",
            "pnm", "dds", "tga",
        ];

        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| EXT.contains(&ext.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
    }

    fn normalize_threshold(threshold: f32) -> f32 {
        // Acepta 0-1.0 (UI) o 0-100 (CLI); convierte a porcentaje
        let mut value = if threshold <= 1.5 {
            threshold * 100.0
        } else {
            threshold
        };
        if !value.is_finite() {
            value = 85.0;
        }
        value.clamp(0.0, 100.0)
    }

    /// Calcula hash perceptual de una imagen
    fn compute_perceptual_hash(&self, path: &std::path::Path) -> Result<PerceptualHash> {
        // Usar catch_unwind para capturar panics que puedan ocurrir
        // en el procesamiento de imágenes corruptas o no soportadas
        let result = panic::catch_unwind(panic::AssertUnwindSafe(|| {
            match image::open(path) {
                Ok(img) => {
                    let hasher = HasherConfig::new()
                        .hash_alg(self.algorithm)
                        .hash_size(4, 4) // hash más pequeño = más rápido
                        .resize_filter(FilterType::Nearest) // reescalado barato
                        .to_hasher();

                    let hash = hasher.hash_image(&img);
                    let bytes = hash.as_bytes().to_vec();

                    Ok::<PerceptualHash, limpiador_core::Error>(PerceptualHash {
                        algorithm: PerceptualHashAlgorithm::PHash,
                        hash: bytes,
                        distance_threshold: 10.0,
                    })
                }
                Err(e) => {
                    // Fallback: si no se puede decodificar la imagen, usar hash de bytes en bruto
                    tracing::debug!(
                        "No se pudo decodificar imagen {}, usando hash de bytes: {}",
                        path.display(),
                        e
                    );
                    let data = fs::read(path).map_err(|read_err| {
                        limpiador_core::Error::Other(format!(
                            "Error leyendo bytes de imagen: {}",
                            read_err
                        ))
                    })?;
                    if data.is_empty() {
                        return Err(limpiador_core::Error::Other(
                            "Archivo de imagen vacío".into(),
                        ));
                    }
                    let digest = blake3::hash(&data);
                    let mut hash = digest.as_bytes().to_vec();
                    hash.truncate(16); // basta para distancia Hamming aproximada
                    Ok::<PerceptualHash, limpiador_core::Error>(PerceptualHash {
                        algorithm: PerceptualHashAlgorithm::PHash,
                        hash,
                        distance_threshold: 10.0,
                    })
                }
            }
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
        let normalized_threshold = Self::normalize_threshold(threshold);
        tracing::info!(
            "Finding similar images for {} files (threshold {:.2}%)",
            files.len(),
            normalized_threshold
        );

        // Filtrar solo imágenes soportadas para evitar fallos y acelerar
        let images: Vec<FileEntry> = files
            .into_iter()
            .filter(|f| Self::is_supported(f.path.as_path()))
            .collect();

        if images.is_empty() {
            tracing::info!("No supported image files to compare.");
            return Ok(Vec::new());
        }

        // Calcular hashes perceptuales en paralelo usando rayon
        // Reutiliza hashes previamente calculados si existen
        let processed = AtomicUsize::new(0);
        let skipped = AtomicUsize::new(0);
        let cached = AtomicUsize::new(0);

        let hashed_files: Vec<(FileEntry, PerceptualHash)> = images
            .into_par_iter()
            .filter_map(|mut file| {
                // Verificar si ya existe un hash perceptual calculado
                if let Some(ref existing_hash) = file.perceptual_hash {
                    if existing_hash.algorithm == PerceptualHashAlgorithm::PHash {
                        cached.fetch_add(1, Ordering::Relaxed);
                        let hash = existing_hash.clone();
                        return Some((file, hash));
                    }
                }

                // Calcular nuevo hash
                match self.compute_perceptual_hash(file.path.as_path()) {
                    Ok(hash) => {
                        processed.fetch_add(1, Ordering::Relaxed);
                        // Guardar el hash en el FileEntry para futuro uso
                        file.perceptual_hash = Some(hash.clone());
                        Some((file, hash))
                    }
                    Err(e) => {
                        tracing::warn!("Skipping file {:?}: {}", file.path, e);
                        skipped.fetch_add(1, Ordering::Relaxed);
                        None
                    }
                }
            })
            .collect();

        let processed_count = processed.load(Ordering::Relaxed);
        let skipped_count = skipped.load(Ordering::Relaxed);
        let cached_count = cached.load(Ordering::Relaxed);

        tracing::info!(
            "Image processing: {} computed, {} cached, {} skipped (total: {})",
            processed_count,
            cached_count,
            skipped_count,
            processed_count + cached_count + skipped_count
        );

        // Agrupar por similitud
        let mut groups: HashMap<usize, Vec<FileEntry>> = HashMap::new();
        let mut group_scores: HashMap<usize, f32> = HashMap::new();
        let mut group_id = 0;
        let mut assigned = vec![false; hashed_files.len()];

        for i in 0..hashed_files.len() {
            if assigned[i] {
                continue;
            }

            let mut current_group = vec![hashed_files[i].0.clone()];
            let mut similarities = vec![100.0_f32]; // el ancla consigo misma
            assigned[i] = true;

            for j in (i + 1)..hashed_files.len() {
                if assigned[j] {
                    continue;
                }

                let similarity =
                    self.calculate_similarity(&hashed_files[i].1.hash, &hashed_files[j].1.hash);

                if similarity >= normalized_threshold {
                    current_group.push(hashed_files[j].0.clone());
                    similarities.push(similarity);
                    assigned[j] = true;
                }
            }

            if current_group.len() > 1 {
                groups.insert(group_id, current_group);
                let avg_similarity =
                    similarities.iter().copied().sum::<f32>() / similarities.len() as f32;
                group_scores.insert(group_id, avg_similarity);
                group_id += 1;
            }
        }

        // Crear DuplicateGroups
        let mut result = Vec::new();

        for (gid, mut files) in groups {
            // Ordenar por tamaño (mayor primero) para que el potencial de ahorro sea realista
            files.sort_by(|a, b| b.metadata.size.0.cmp(&a.metadata.size.0));

            let total_size: u64 = files.iter().map(|f| f.metadata.size.0).sum();
            let potential_savings = if files.len() > 1 {
                total_size - files[0].metadata.size.0
            } else {
                0
            };

            let similarity_pct = group_scores.get(&gid).copied().unwrap_or(normalized_threshold);

            result.push(DuplicateGroup {
                id: Uuid::new_v4(),
                files,
                total_size: limpiador_core::FileSize(total_size),
                potential_savings: limpiador_core::FileSize(potential_savings),
                similarity: Similarity::from_percentage(similarity_pct),
            });
        }

        tracing::info!("Found {} similar image groups", result.len());
        Ok(result)
    }
}





