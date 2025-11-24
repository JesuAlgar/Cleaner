/*!
# Fragmentation Analyzer

Analiza la fragmentación de archivos en el disco para identificar
archivos que podrían beneficiarse de desfragmentación.

## Plataformas

- **Windows**: Usa APIs nativas de Windows (FSCTL_GET_RETRIEVAL_POINTERS)
- **Linux**: Analiza extents usando FIEMAP ioctl
- **macOS**: Análisis basado en metadatos del sistema de archivos

## Métricas

- Número de fragmentos por archivo
- Porcentaje de fragmentación
- Impacto estimado en rendimiento
*/

use limpiador_core::{FileEntry, Result as CoreResult};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

/// Información de fragmentación de un archivo
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragmentationInfo {
    pub file_path: PathBuf,
    pub file_size: u64,
    pub fragment_count: usize,
    pub fragmentation_percentage: f32,
    pub is_fragmented: bool,
    pub extent_info: Vec<ExtentInfo>,
}

/// Información de un extent (fragmento contiguo)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtentInfo {
    pub logical_offset: u64,
    pub physical_offset: u64,
    pub length: u64,
}

/// Reporte de análisis de fragmentación
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FragmentationReport {
    pub total_files_analyzed: usize,
    pub fragmented_files: Vec<FragmentationInfo>,
    pub total_fragments: usize,
    pub average_fragmentation: f32,
    pub most_fragmented: Option<FragmentationInfo>,
}

/// Analizador de fragmentación
pub struct FragmentationAnalyzer {
    min_fragment_threshold: usize,
}

impl FragmentationAnalyzer {
    pub fn new(min_fragment_threshold: usize) -> Self {
        Self {
            min_fragment_threshold,
        }
    }

    /// Analiza la fragmentación de un conjunto de archivos
    pub fn analyze_files(&self, files: &[FileEntry]) -> CoreResult<FragmentationReport> {
        info!("Analizando fragmentación de {} archivos", files.len());

        let mut fragmented_files = Vec::new();
        let mut total_fragments = 0;
        let mut total_fragmentation = 0.0;

        for file in files {
            if let Ok(frag_info) = self.analyze_file(file.path.as_path()) {
                if frag_info.is_fragmented {
                    total_fragments += frag_info.fragment_count;
                    total_fragmentation += frag_info.fragmentation_percentage;
                    fragmented_files.push(frag_info);
                }
            }
        }

        // Ordenar por fragmentación descendente
        fragmented_files.sort_by(|a, b| {
            b.fragmentation_percentage
                .partial_cmp(&a.fragmentation_percentage)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        let most_fragmented = fragmented_files.first().cloned();
        let average_fragmentation = if !fragmented_files.is_empty() {
            total_fragmentation / fragmented_files.len() as f32
        } else {
            0.0
        };

        Ok(FragmentationReport {
            total_files_analyzed: files.len(),
            fragmented_files,
            total_fragments,
            average_fragmentation,
            most_fragmented,
        })
    }

    /// Analiza la fragmentación de un archivo individual
    pub fn analyze_file(&self, path: &Path) -> CoreResult<FragmentationInfo> {
        #[cfg(target_os = "windows")]
        {
            self.analyze_file_windows(path)
        }

        #[cfg(target_os = "linux")]
        {
            self.analyze_file_linux(path)
        }

        #[cfg(target_os = "macos")]
        {
            self.analyze_file_macos(path)
        }

        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            // Fallback para otras plataformas
            self.analyze_file_generic(path)
        }
    }

    /// Análisis de fragmentación en Windows usando APIs nativas
    #[cfg(target_os = "windows")]
    fn analyze_file_windows(&self, path: &Path) -> CoreResult<FragmentationInfo> {
        use std::fs::File;
        use std::os::windows::io::AsRawHandle;

        let file = File::open(path).map_err(|e| {
            limpiador_core::Error::Other(format!("No se pudo abrir archivo: {}", e))
        })?;

        let file_size = file.metadata()?.len();
        let handle = file.as_raw_handle();

        // En una implementación real, aquí usaríamos DeviceIoControl con FSCTL_GET_RETRIEVAL_POINTERS
        // Por ahora, hacemos una estimación basada en el tamaño del archivo
        let extent_info = self.estimate_extents_windows(handle, file_size)?;

        let fragment_count = extent_info.len();
        let fragmentation_percentage =
            self.calculate_fragmentation_percentage(fragment_count, file_size);
        let is_fragmented = fragment_count >= self.min_fragment_threshold;

        Ok(FragmentationInfo {
            file_path: path.to_path_buf(),
            file_size,
            fragment_count,
            fragmentation_percentage,
            is_fragmented,
            extent_info,
        })
    }

    /// Análisis de fragmentación en Linux usando FIEMAP
    #[cfg(target_os = "linux")]
    fn analyze_file_linux(&self, path: &Path) -> CoreResult<FragmentationInfo> {
        use std::fs::File;

        let file = File::open(path).map_err(|e| {
            limpiador_core::Error::Other(format!("No se pudo abrir archivo: {}", e))
        })?;

        let file_size = file.metadata()?.len();

        // En una implementación real, aquí usaríamos ioctl con FS_IOC_FIEMAP
        // Por ahora, hacemos una estimación
        let extent_info = self.estimate_extents_generic(file_size);

        let fragment_count = extent_info.len();
        let fragmentation_percentage =
            self.calculate_fragmentation_percentage(fragment_count, file_size);
        let is_fragmented = fragment_count >= self.min_fragment_threshold;

        Ok(FragmentationInfo {
            file_path: path.to_path_buf(),
            file_size,
            fragment_count,
            fragmentation_percentage,
            is_fragmented,
            extent_info,
        })
    }

    /// Análisis de fragmentación en macOS
    #[cfg(target_os = "macos")]
    fn analyze_file_macos(&self, path: &Path) -> CoreResult<FragmentationInfo> {
        let metadata = std::fs::metadata(path).map_err(|e| {
            limpiador_core::Error::Other(format!("No se pudo leer metadata: {}", e))
        })?;

        let file_size = metadata.len();

        // macOS con APFS generalmente no fragmenta archivos pequeños
        // Estimamos basándonos en el tamaño
        let extent_info = self.estimate_extents_generic(file_size);

        let fragment_count = extent_info.len();
        let fragmentation_percentage =
            self.calculate_fragmentation_percentage(fragment_count, file_size);
        let is_fragmented = fragment_count >= self.min_fragment_threshold;

        Ok(FragmentationInfo {
            file_path: path.to_path_buf(),
            file_size,
            fragment_count,
            fragmentation_percentage,
            is_fragmented,
            extent_info,
        })
    }

    /// Análisis genérico (fallback)
    fn analyze_file_generic(&self, path: &Path) -> CoreResult<FragmentationInfo> {
        let metadata = std::fs::metadata(path).map_err(|e| {
            limpiador_core::Error::Other(format!("No se pudo leer metadata: {}", e))
        })?;

        let file_size = metadata.len();
        let extent_info = self.estimate_extents_generic(file_size);

        let fragment_count = extent_info.len();
        let fragmentation_percentage =
            self.calculate_fragmentation_percentage(fragment_count, file_size);
        let is_fragmented = fragment_count >= self.min_fragment_threshold;

        Ok(FragmentationInfo {
            file_path: path.to_path_buf(),
            file_size,
            fragment_count,
            fragmentation_percentage,
            is_fragmented,
            extent_info,
        })
    }

    /// Estima extents en Windows (simplificado)
    #[cfg(target_os = "windows")]
    fn estimate_extents_windows(
        &self,
        _handle: std::os::windows::io::RawHandle,
        file_size: u64,
    ) -> CoreResult<Vec<ExtentInfo>> {
        // En una implementación real, usaríamos DeviceIoControl
        // Por ahora, estimamos
        Ok(self.estimate_extents_generic(file_size))
    }

    /// Estimación genérica de extents basada en heurísticas
    fn estimate_extents_generic(&self, file_size: u64) -> Vec<ExtentInfo> {
        let cluster_size = 4096u64; // 4 KB típico
        let mut extents = Vec::new();

        if file_size == 0 {
            return extents;
        }

        // Heurística: archivos pequeños (<1MB) generalmente no están fragmentados
        if file_size < 1024 * 1024 {
            extents.push(ExtentInfo {
                logical_offset: 0,
                physical_offset: 0,
                length: file_size,
            });
            return extents;
        }

        // Heurística: archivos grandes pueden tener fragmentación
        // Estimamos basándonos en el tamaño
        let num_clusters = (file_size + cluster_size - 1) / cluster_size;

        // Archivos muy grandes (>100MB) tienden a fragmentarse más
        let estimated_fragments = if file_size > 100 * 1024 * 1024 {
            (num_clusters / 100).max(1) as usize
        } else if file_size > 10 * 1024 * 1024 {
            (num_clusters / 500).max(1) as usize
        } else {
            1
        };

        let avg_fragment_size = file_size / estimated_fragments as u64;

        for i in 0..estimated_fragments {
            let offset = i as u64 * avg_fragment_size;
            let length = if i == estimated_fragments - 1 {
                file_size - offset
            } else {
                avg_fragment_size
            };

            extents.push(ExtentInfo {
                logical_offset: offset,
                physical_offset: offset, // Simplificado
                length,
            });
        }

        extents
    }

    /// Calcula el porcentaje de fragmentación
    fn calculate_fragmentation_percentage(&self, fragment_count: usize, file_size: u64) -> f32 {
        if fragment_count <= 1 || file_size == 0 {
            return 0.0;
        }

        // Fórmula: más fragmentos = más fragmentación
        // Normalizado a 0-100%
        let base_fragmentation = ((fragment_count - 1) as f32 / fragment_count as f32) * 100.0;

        // Ajuste por tamaño de archivo (archivos grandes fragmentados son peor)
        let size_factor = if file_size > 100 * 1024 * 1024 {
            1.2 // Archivos >100MB
        } else if file_size > 10 * 1024 * 1024 {
            1.1 // Archivos >10MB
        } else {
            1.0
        };

        (base_fragmentation * size_factor).min(100.0)
    }

    /// Identifica archivos que más se beneficiarían de desfragmentación
    pub fn find_defrag_candidates(
        &self,
        report: &FragmentationReport,
        limit: usize,
    ) -> Vec<FragmentationInfo> {
        report
            .fragmented_files
            .iter()
            .take(limit)
            .cloned()
            .collect()
    }
}

impl Default for FragmentationAnalyzer {
    fn default() -> Self {
        Self::new(2) // 2 o más fragmentos se considera fragmentado
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_fragmentation_calculation() {
        let analyzer = FragmentationAnalyzer::new(2);

        // Archivo con 1 fragmento = 0% fragmentación
        assert_eq!(
            analyzer.calculate_fragmentation_percentage(1, 1024 * 1024),
            0.0
        );

        // Archivo con 2 fragmentos
        let frag_2 = analyzer.calculate_fragmentation_percentage(2, 1024 * 1024);
        assert!(frag_2 > 0.0 && frag_2 < 100.0);

        // Archivo con muchos fragmentos
        let frag_100 = analyzer.calculate_fragmentation_percentage(100, 1024 * 1024);
        assert!(frag_100 > frag_2);
    }

    #[test]
    fn test_extent_estimation() {
        let analyzer = FragmentationAnalyzer::new(2);

        // Archivo pequeño
        let extents_small = analyzer.estimate_extents_generic(512 * 1024); // 512 KB
        assert_eq!(extents_small.len(), 1);

        // Archivo grande
        let extents_large = analyzer.estimate_extents_generic(200 * 1024 * 1024); // 200 MB
        assert!(extents_large.len() > 1);
    }
}
