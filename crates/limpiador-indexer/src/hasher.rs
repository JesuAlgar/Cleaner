/*!
# Hasher

Módulo de hashing ultrarrápido con BLAKE3 y soporte para memory mapping.
Pipeline optimizado de dos fases: hash parcial para filtrado rápido,
luego hash completo solo para candidatos a duplicados.
*/

use limpiador_core::{Error, HashDigest, Result};
use memmap2::Mmap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Opciones de configuración para el hasher
#[derive(Debug, Clone)]
pub struct HashOptions {
    /// Tamaño en KB del hash parcial (primeros y últimos N KB)
    pub partial_size_kb: usize,
    /// Usar BLAKE3 (true) o SHA-256 (false)
    pub use_blake3: bool,
    /// Umbral en bytes para usar memory mapping
    pub mmap_threshold: u64,
    /// Tamaño del buffer para lectura sin mmap
    pub buffer_size: usize,
}

impl Default for HashOptions {
    fn default() -> Self {
        Self {
            partial_size_kb: 64,               // 64 KB de cada extremo
            use_blake3: true,                  // BLAKE3 por defecto (más rápido)
            mmap_threshold: 100 * 1024 * 1024, // 100 MB
            buffer_size: 8 * 1024 * 1024,      // 8 MB buffer
        }
    }
}

/// Hasher principal para archivos
pub struct Hasher {
    options: HashOptions,
}

impl Hasher {
    pub fn new(options: HashOptions) -> Self {
        Self { options }
    }

    /// Calcula hash parcial rápido (primeros y últimos N KB)
    /// Usado para filtrado rápido de candidatos a duplicados
    pub fn hash_partial(&self, path: &Path) -> Result<HashDigest> {
        let mut file = File::open(path).map_err(|e| {
            tracing::warn!("Failed to open file for partial hash: {:?}", path);
            Error::Io { source: e }
        })?;

        let file_size = file.metadata()?.len();
        let chunk_size = (self.options.partial_size_kb * 1024) as u64;

        if self.options.use_blake3 {
            self.blake3_partial(&mut file, file_size, chunk_size)
        } else {
            self.sha256_partial(&mut file, file_size, chunk_size)
        }
    }

    /// Calcula hash completo del archivo
    /// Usa memory mapping para archivos grandes, buffer para pequeños
    pub fn hash_full(&self, path: &Path) -> Result<HashDigest> {
        let file = File::open(path).map_err(|e| {
            tracing::warn!("Failed to open file for full hash: {:?}", path);
            Error::Io { source: e }
        })?;

        let file_size = file.metadata()?.len();

        // Decidir estrategia según tamaño del archivo
        if file_size == 0 {
            // Archivo vacío: hash de string vacía
            return if self.options.use_blake3 {
                Ok(HashDigest::Blake3(*blake3::hash(b"").as_bytes()))
            } else {
                use sha2::{Digest, Sha256};
                let hash = Sha256::digest(b"");
                Ok(HashDigest::Sha256(hash.into()))
            };
        }

        if file_size >= self.options.mmap_threshold {
            // Archivo grande: usar memory mapping
            self.hash_full_mmap(file, path)
        } else {
            // Archivo pequeño/mediano: usar buffer
            self.hash_full_buffered(file)
        }
    }

    /// Hash completo usando memory mapping (para archivos grandes)
    fn hash_full_mmap(&self, file: File, path: &Path) -> Result<HashDigest> {
        // Memory mapping es seguro porque solo leemos
        let mmap = unsafe {
            Mmap::map(&file).map_err(|e| {
                tracing::warn!("Failed to mmap file {:?}, falling back to buffered", path);
                Error::Other(format!("mmap failed: {}", e))
            })?
        };

        if self.options.use_blake3 {
            // BLAKE3 puede usar el mmap directamente
            let hash = blake3::hash(&mmap);
            Ok(HashDigest::Blake3(*hash.as_bytes()))
        } else {
            use sha2::{Digest, Sha256};
            let mut hasher = Sha256::new();
            hasher.update(&mmap);
            Ok(HashDigest::Sha256(hasher.finalize().into()))
        }
    }

    /// Hash completo usando buffer (para archivos pequeños/medianos)
    fn hash_full_buffered(&self, mut file: File) -> Result<HashDigest> {
        if self.options.use_blake3 {
            let mut hasher = blake3::Hasher::new();
            let mut buffer = vec![0u8; self.options.buffer_size];

            loop {
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buffer[..n]);
            }

            let hash = hasher.finalize();
            Ok(HashDigest::Blake3(*hash.as_bytes()))
        } else {
            use sha2::{Digest, Sha256};
            let mut hasher = Sha256::new();
            let mut buffer = vec![0u8; self.options.buffer_size];

            loop {
                let n = file.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                hasher.update(&buffer[..n]);
            }

            Ok(HashDigest::Sha256(hasher.finalize().into()))
        }
    }

    /// Hash parcial con BLAKE3
    fn blake3_partial(
        &self,
        file: &mut File,
        file_size: u64,
        chunk_size: u64,
    ) -> Result<HashDigest> {
        let mut hasher = blake3::Hasher::new();

        // Leer primeros N KB
        let to_read = chunk_size.min(file_size) as usize;
        let mut buffer = vec![0u8; to_read];
        file.read_exact(&mut buffer)?;
        hasher.update(&buffer);

        // Si el archivo es grande, leer también últimos N KB
        if file_size > chunk_size * 2 {
            // Seek a los últimos N KB
            file.seek(SeekFrom::End(-(chunk_size as i64)))?;
            let mut buffer = vec![0u8; chunk_size as usize];
            file.read_exact(&mut buffer)?;
            hasher.update(&buffer);
        }

        let hash = hasher.finalize();
        Ok(HashDigest::Blake3(*hash.as_bytes()))
    }

    /// Hash parcial con SHA-256
    fn sha256_partial(
        &self,
        file: &mut File,
        file_size: u64,
        chunk_size: u64,
    ) -> Result<HashDigest> {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();

        // Leer primeros N KB
        let to_read = chunk_size.min(file_size) as usize;
        let mut buffer = vec![0u8; to_read];
        file.read_exact(&mut buffer)?;
        hasher.update(&buffer);

        // Si el archivo es grande, leer también últimos N KB
        if file_size > chunk_size * 2 {
            file.seek(SeekFrom::End(-(chunk_size as i64)))?;
            let mut buffer = vec![0u8; chunk_size as usize];
            file.read_exact(&mut buffer)?;
            hasher.update(&buffer);
        }

        Ok(HashDigest::Sha256(hasher.finalize().into()))
    }

    /// Verifica que un archivo coincide con un hash esperado
    pub fn verify(&self, path: &Path, expected: &HashDigest) -> Result<bool> {
        let actual = self.hash_full(path)?;
        Ok(actual == *expected)
    }

    /// Calcula hash de un buffer en memoria (útil para tests)
    pub fn hash_bytes(&self, data: &[u8]) -> HashDigest {
        if self.options.use_blake3 {
            HashDigest::Blake3(*blake3::hash(data).as_bytes())
        } else {
            use sha2::{Digest, Sha256};
            let hash = Sha256::digest(data);
            HashDigest::Sha256(hash.into())
        }
    }

    /// Estima el tiempo de hashing basado en el tamaño del archivo
    /// Retorna microsegundos estimados
    pub fn estimate_time_us(&self, file_size: u64) -> u64 {
        // BLAKE3 puede hacer ~1-4 GB/s en hardware moderno
        // SHA-256 hace ~200-500 MB/s
        let throughput_bytes_per_us = if self.options.use_blake3 {
            2000 // ~2 GB/s promedio
        } else {
            350 // ~350 MB/s promedio
        };

        file_size / throughput_bytes_per_us
    }
}

impl Default for Hasher {
    fn default() -> Self {
        Self::new(HashOptions::default())
    }
}

/// Hasher paralelo para procesar múltiples archivos
/// Usa Rayon para paralelizar el hashing de múltiples archivos
pub struct ParallelHasher {
    hasher: Hasher,
}

impl ParallelHasher {
    pub fn new(options: HashOptions) -> Self {
        Self {
            hasher: Hasher::new(options),
        }
    }

    /// Calcula hashes parciales de múltiples archivos en paralelo
    pub fn hash_partial_batch(&self, paths: &[&Path]) -> Vec<Result<HashDigest>> {
        use rayon::prelude::*;

        paths
            .par_iter()
            .map(|path| self.hasher.hash_partial(path))
            .collect()
    }

    /// Calcula hashes completos de múltiples archivos en paralelo
    pub fn hash_full_batch(&self, paths: &[&Path]) -> Vec<Result<HashDigest>> {
        use rayon::prelude::*;

        paths
            .par_iter()
            .map(|path| self.hasher.hash_full(path))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn test_hash_empty_file() {
        let mut temp_file = NamedTempFile::new().unwrap();
        temp_file.write_all(b"").unwrap();
        temp_file.flush().unwrap();

        let hasher = Hasher::default();
        let hash = hasher.hash_full(temp_file.path()).unwrap();

        // El hash de un archivo vacío debe ser consistente
        match hash {
            HashDigest::Blake3(_) => {
                // Hash de string vacía con BLAKE3
                let expected = blake3::hash(b"");
                assert_eq!(hash, HashDigest::Blake3(*expected.as_bytes()));
            }
            _ => panic!("Expected BLAKE3 hash"),
        }
    }

    #[test]
    fn test_hash_small_file() {
        let mut temp_file = NamedTempFile::new().unwrap();
        let content = b"Hello, World!";
        temp_file.write_all(content).unwrap();
        temp_file.flush().unwrap();

        let hasher = Hasher::default();
        let hash = hasher.hash_full(temp_file.path()).unwrap();

        // Verificar que es un hash válido
        match hash {
            HashDigest::Blake3(bytes) => {
                assert_eq!(bytes.len(), 32);
            }
            _ => panic!("Expected BLAKE3 hash"),
        }
    }

    #[test]
    fn test_hash_partial_vs_full() {
        let mut temp_file = NamedTempFile::new().unwrap();
        let content = vec![0u8; 1024 * 200]; // 200 KB
        temp_file.write_all(&content).unwrap();
        temp_file.flush().unwrap();

        let hasher = Hasher::default();
        let partial = hasher.hash_partial(temp_file.path()).unwrap();
        let full = hasher.hash_full(temp_file.path()).unwrap();

        // Hashes parcial y completo deben ser diferentes
        assert_ne!(partial.as_hex(), full.as_hex());
    }

    #[test]
    fn test_hash_verify() {
        let mut temp_file = NamedTempFile::new().unwrap();
        temp_file.write_all(b"Test content").unwrap();
        temp_file.flush().unwrap();

        let hasher = Hasher::default();
        let hash = hasher.hash_full(temp_file.path()).unwrap();

        // Verificación debe pasar
        assert!(hasher.verify(temp_file.path(), &hash).unwrap());
    }

    #[test]
    fn test_hash_same_content() {
        let content = b"Same content";

        let mut file1 = NamedTempFile::new().unwrap();
        file1.write_all(content).unwrap();
        file1.flush().unwrap();

        let mut file2 = NamedTempFile::new().unwrap();
        file2.write_all(content).unwrap();
        file2.flush().unwrap();

        let hasher = Hasher::default();
        let hash1 = hasher.hash_full(file1.path()).unwrap();
        let hash2 = hasher.hash_full(file2.path()).unwrap();

        // Mismo contenido debe producir mismo hash
        assert_eq!(hash1.as_hex(), hash2.as_hex());
    }

    #[test]
    fn test_parallel_hasher() {
        let mut files = Vec::new();
        for i in 0..5 {
            let mut file = NamedTempFile::new().unwrap();
            file.write_all(format!("Content {}", i).as_bytes()).unwrap();
            file.flush().unwrap();
            files.push(file);
        }

        let paths: Vec<&Path> = files.iter().map(|f| f.path()).collect();

        let parallel_hasher = ParallelHasher::new(HashOptions::default());
        let hashes = parallel_hasher.hash_full_batch(&paths);

        // Todos los hashes deben calcularse exitosamente
        assert_eq!(hashes.len(), 5);
        assert!(hashes.iter().all(|h| h.is_ok()));

        // Hashes deben ser diferentes (contenido diferente)
        let hex_hashes: Vec<String> = hashes
            .iter()
            .filter_map(|h| h.as_ref().ok())
            .map(|h| h.as_hex())
            .collect();

        let unique_hashes: std::collections::HashSet<_> = hex_hashes.iter().collect();
        assert_eq!(unique_hashes.len(), 5);
    }
}
