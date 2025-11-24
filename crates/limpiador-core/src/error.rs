/*!
# Error Handling

Sistema de manejo de errores unificado para toda la aplicación.
Diseñado para ser informativo sin comprometer la privacidad.
*/

use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Error, Debug)]
pub enum Error {
    /// Errores de I/O del sistema de archivos
    #[error("Error de I/O: {source}")]
    Io {
        #[from]
        source: std::io::Error,
    },

    /// Error al acceder a un archivo protegido del sistema
    #[error("Archivo protegido del sistema: {path}")]
    ProtectedSystemFile { path: PathBuf },

    /// Error en operaciones de hashing
    #[error("Error al calcular hash: {reason}")]
    HashError { reason: String },

    /// Error en operaciones de base de datos
    #[error("Error de base de datos: {reason}")]
    DatabaseError { reason: String },

    /// Error en operaciones de compresión
    #[error("Error de compresión: {reason}")]
    CompressionError { reason: String },

    /// Error en operaciones de descompresión
    #[error("Error de descompresión: {reason}")]
    DecompressionError { reason: String },

    /// Error de configuración inválida
    #[error("Configuración inválida: {reason}")]
    InvalidConfig { reason: String },

    /// Error al parsear reglas
    #[error("Error al parsear reglas: {reason}")]
    RuleParseError { reason: String },

    /// Archivo no encontrado
    #[error("Archivo no encontrado: {path}")]
    FileNotFound { path: PathBuf },

    /// Permiso denegado
    #[error("Permiso denegado: {path}")]
    PermissionDenied { path: PathBuf },

    /// Operación cancelada por el usuario
    #[error("Operación cancelada por el usuario")]
    Cancelled,

    /// Error de cuarentena
    #[error("Error de cuarentena: {reason}")]
    QuarantineError { reason: String },

    /// Verificación de integridad fallida
    #[error("Verificación de integridad fallida: esperado {expected}, obtenido {actual}")]
    IntegrityCheckFailed { expected: String, actual: String },

    /// Error en procesamiento de video
    #[error("Error al procesar video: {reason}")]
    VideoProcessingError { reason: String },

    /// Error en procesamiento de documentos
    #[error("Error al procesar documento: {reason}")]
    DocumentProcessingError { reason: String },

    /// Error general con contexto
    #[error("{0}")]
    Other(String),
}

// Conversiones desde errores de librerías externas
impl From<rusqlite::Error> for Error {
    fn from(err: rusqlite::Error) -> Self {
        Error::DatabaseError {
            reason: err.to_string(),
        }
    }
}

impl From<notify::Error> for Error {
    fn from(err: notify::Error) -> Self {
        Error::Other(format!("Error del monitor de archivos: {}", err))
    }
}

impl From<serde_json::Error> for Error {
    fn from(err: serde_json::Error) -> Self {
        Error::Other(format!("Error de serialización JSON: {}", err))
    }
}

impl Error {
    /// Determina si el error es recuperable
    pub fn is_recoverable(&self) -> bool {
        matches!(
            self,
            Error::Cancelled | Error::PermissionDenied { .. } | Error::FileNotFound { .. }
        )
    }

    /// Determina si el error indica un problema de seguridad
    pub fn is_security_related(&self) -> bool {
        matches!(
            self,
            Error::ProtectedSystemFile { .. }
                | Error::IntegrityCheckFailed { .. }
                | Error::PermissionDenied { .. }
        )
    }
}
