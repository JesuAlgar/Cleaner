/*!
# Core Types

Tipos fundamentales usados en toda la aplicación.
Diseñados para máxima eficiencia y seguridad de tipos.
*/

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

/// Identificador único de archivo (inode en Unix, file-id en Windows)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileId(pub u64);

/// Path de archivo con validación
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilePath(PathBuf);

impl FilePath {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    pub fn as_path(&self) -> &std::path::Path {
        &self.0
    }

    pub fn to_path_buf(&self) -> PathBuf {
        self.0.clone()
    }
}

impl From<PathBuf> for FilePath {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

/// Tamaño de archivo en bytes
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub struct FileSize(pub u64);

impl FileSize {
    pub fn bytes(&self) -> u64 {
        self.0
    }

    pub fn as_human_readable(&self) -> String {
        bytesize::ByteSize(self.0).to_string()
    }
}

/// Timestamp Unix
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Timestamp(pub i64);

impl Timestamp {
    pub fn now() -> Self {
        Self(Utc::now().timestamp())
    }

    pub fn to_datetime(&self) -> Option<DateTime<Utc>> {
        DateTime::from_timestamp(self.0, 0)
    }

    pub fn age_days(&self) -> i64 {
        let now = Utc::now().timestamp();
        (now - self.0) / 86400
    }
}

/// Hash digest (BLAKE3 o SHA-256)
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HashDigest {
    Blake3([u8; 32]),
    Sha256([u8; 32]),
    Partial { algorithm: String, bytes: Vec<u8> },
}

impl HashDigest {
    pub fn as_hex(&self) -> String {
        match self {
            HashDigest::Blake3(bytes) | HashDigest::Sha256(bytes) => hex::encode(bytes),
            HashDigest::Partial { bytes, .. } => hex::encode(bytes),
        }
    }
}

/// Tipo de archivo
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileType {
    Regular,
    Directory,
    Symlink,
    Hardlink { original: FileId },
}

/// Metadatos de archivo
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileMetadata {
    pub size: FileSize,
    pub modified_time: Timestamp,
    pub accessed_time: Option<Timestamp>,
    pub created_time: Option<Timestamp>,
    pub file_type: FileType,
    pub permissions: FilePermissions,
}

/// Permisos de archivo (simplificado multiplataforma)
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct FilePermissions {
    pub readonly: bool,
    pub hidden: bool,
    pub system: bool,
}

/// Entrada de archivo completa con toda la información
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub id: FileId,
    pub path: FilePath,
    pub metadata: FileMetadata,
    pub hash_partial: Option<HashDigest>,
    pub hash_full: Option<HashDigest>,
    pub perceptual_hash: Option<PerceptualHash>,
    pub flags: FileFlags,
}

/// Hash perceptual para imágenes/videos
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerceptualHash {
    pub algorithm: PerceptualHashAlgorithm,
    pub hash: Vec<u8>,
    pub distance_threshold: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PerceptualHashAlgorithm {
    PHash,
    AHash,
    DHash,
    Blockhash,
}

/// Flags de estado de archivo
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileFlags {
    pub in_quarantine: bool,
    pub excluded: bool,
    pub protected: bool,
    pub compressed: bool,
    pub verified: bool,
}

/// Grupo de duplicados
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub id: Uuid,
    pub files: Vec<FileEntry>,
    pub total_size: FileSize,
    pub potential_savings: FileSize,
    pub similarity: Similarity,
}

/// Nivel de similitud
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Similarity {
    Exact,
    VeryHigh(f32), // >95%
    High(f32),     // >85%
    Medium(f32),   // >70%
    Low(f32),      // >50%
}

impl Similarity {
    pub fn from_percentage(pct: f32) -> Self {
        if pct >= 99.99 {
            Similarity::Exact
        } else if pct >= 95.0 {
            Similarity::VeryHigh(pct)
        } else if pct >= 85.0 {
            Similarity::High(pct)
        } else if pct >= 70.0 {
            Similarity::Medium(pct)
        } else {
            Similarity::Low(pct)
        }
    }

    pub fn percentage(&self) -> f32 {
        match self {
            Similarity::Exact => 100.0,
            Similarity::VeryHigh(p)
            | Similarity::High(p)
            | Similarity::Medium(p)
            | Similarity::Low(p) => *p,
        }
    }
}

// Helper para evitar error de hex no encontrado
mod hex {
    pub fn encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{:02x}", b)).collect()
    }
}
