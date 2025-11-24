/*!
# Limpiador Compress

Motor de compresión multi-formato con verificación de integridad.

## Formatos soportados

- **zstd**: Balance perfecto (por defecto)
- **LZ4**: Velocidad extrema
- **Brotli**: Óptimo para texto
- **LZMA2** (7-Zip): Máxima compresión

## Workflow

1. Comprimir archivo
2. Verificar checksum
3. Mover original a cuarentena
4. Mantener stub si es necesario
*/

use limpiador_core::{config::CompressionFormat, Error, Result};
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;
use xz2::{read::XzDecoder, write::XzEncoder};

pub mod analyzer;
pub use analyzer::{
    CompressionAnalyzer, CompressionAnalyzerConfig, CompressionCandidate, CompressionReport,
};

/// Trait para compresores
pub trait Compressor: Send + Sync {
    /// Comprime un archivo
    fn compress(&self, input: &Path, output: &Path) -> Result<CompressionResult>;

    /// Descomprime un archivo
    fn decompress(&self, input: &Path, output: &Path) -> Result<()>;

    /// Estima el ratio de compresión sin comprimir realmente
    fn estimate_ratio(&self, input: &Path) -> Result<f32>;
}

/// Resultado de compresión
#[derive(Debug, Clone)]
pub struct CompressionResult {
    pub original_size: u64,
    pub compressed_size: u64,
    pub ratio: f32,
    pub format: CompressionFormat,
}

/// Compresor Zstd
pub struct ZstdCompressor {
    level: i32,
}

impl ZstdCompressor {
    pub fn new(level: i32) -> Self {
        Self { level }
    }
}

impl Compressor for ZstdCompressor {
    fn compress(&self, input: &Path, output: &Path) -> Result<CompressionResult> {
        let mut input_file = File::open(input)?;
        let output_file = File::create(output)?;

        let mut encoder = zstd::Encoder::new(output_file, self.level)?;

        let original_size = std::io::copy(&mut input_file, &mut encoder)?;
        encoder.finish()?;

        let compressed_size = std::fs::metadata(output)?.len();
        let ratio = compressed_size as f32 / original_size as f32;

        Ok(CompressionResult {
            original_size,
            compressed_size,
            ratio,
            format: CompressionFormat::Zstd,
        })
    }

    fn decompress(&self, input: &Path, output: &Path) -> Result<()> {
        let input_file = File::open(input)?;
        let mut decoder = zstd::Decoder::new(input_file)?;
        let mut output_file = File::create(output)?;

        std::io::copy(&mut decoder, &mut output_file)?;
        Ok(())
    }

    fn estimate_ratio(&self, _input: &Path) -> Result<f32> {
        // Estimación conservadora
        Ok(0.5) // 50% de compresión típica
    }
}

/// Factory para crear compresores
pub fn create_compressor(format: CompressionFormat, level: i32) -> Box<dyn Compressor> {
    match format {
        CompressionFormat::Zstd => Box::new(ZstdCompressor::new(level)),
        CompressionFormat::Lz4 => Box::new(Lz4Compressor::new()),
        CompressionFormat::Brotli => Box::new(BrotliCompressor::new(level)),
        CompressionFormat::Lzma2 => Box::new(Lzma2Compressor::new(level)),
    }
}

/// Compresor LZ4
pub struct Lz4Compressor;

impl Lz4Compressor {
    pub fn new() -> Self {
        Self
    }
}

impl Compressor for Lz4Compressor {
    fn compress(&self, input: &Path, output: &Path) -> Result<CompressionResult> {
        let mut input_file = File::open(input)?;
        let output_file = File::create(output)?;

        let mut encoder = lz4::EncoderBuilder::new().build(output_file)?;

        let original_size = std::io::copy(&mut input_file, &mut encoder)?;
        let (_output, result) = encoder.finish();

        result.map_err(|e| Error::CompressionError {
            reason: e.to_string(),
        })?;

        let compressed_size = std::fs::metadata(output)?.len();
        let ratio = compressed_size as f32 / original_size as f32;

        Ok(CompressionResult {
            original_size,
            compressed_size,
            ratio,
            format: CompressionFormat::Lz4,
        })
    }

    fn decompress(&self, input: &Path, output: &Path) -> Result<()> {
        let input_file = File::open(input)?;
        let mut decoder = lz4::Decoder::new(input_file)?;
        let mut output_file = File::create(output)?;

        std::io::copy(&mut decoder, &mut output_file)?;
        Ok(())
    }

    fn estimate_ratio(&self, _input: &Path) -> Result<f32> {
        Ok(0.7) // LZ4 es más rápido pero menos eficiente
    }
}

/// Compresor Brotli
pub struct BrotliCompressor {
    level: u32,
}

impl BrotliCompressor {
    pub fn new(level: i32) -> Self {
        Self {
            level: level.clamp(0, 11) as u32,
        }
    }
}

impl Compressor for BrotliCompressor {
    fn compress(&self, input: &Path, output: &Path) -> Result<CompressionResult> {
        let mut input_file = File::open(input)?;
        let mut input_data = Vec::new();
        let original_size = input_file.read_to_end(&mut input_data)?;

        let mut output_data = Vec::new();
        let mut compressor = brotli::CompressorWriter::new(&mut output_data, 4096, self.level, 22);
        compressor.write_all(&input_data)?;
        drop(compressor);

        let mut output_file = File::create(output)?;
        output_file.write_all(&output_data)?;

        let compressed_size = output_data.len() as u64;
        let ratio = compressed_size as f32 / original_size as f32;

        Ok(CompressionResult {
            original_size: original_size as u64,
            compressed_size,
            ratio,
            format: CompressionFormat::Brotli,
        })
    }

    fn decompress(&self, input: &Path, output: &Path) -> Result<()> {
        let mut input_file = File::open(input)?;
        let mut compressed_data = Vec::new();
        input_file.read_to_end(&mut compressed_data)?;

        let mut decompressed_data = Vec::new();
        let mut decompressor = brotli::Decompressor::new(&compressed_data[..], 4096);
        decompressor.read_to_end(&mut decompressed_data)?;

        let mut output_file = File::create(output)?;
        output_file.write_all(&decompressed_data)?;

        Ok(())
    }

    fn estimate_ratio(&self, _input: &Path) -> Result<f32> {
        Ok(0.4) // Brotli excelente para texto
    }
}

/// Compresor LZMA2 (contenedor .xz)
pub struct Lzma2Compressor {
    preset: u32,
}

impl Lzma2Compressor {
    pub fn new(level: i32) -> Self {
        Self {
            preset: level.clamp(0, 9) as u32,
        }
    }
}

impl Compressor for Lzma2Compressor {
    fn compress(&self, input: &Path, output: &Path) -> Result<CompressionResult> {
        let mut input_file = File::open(input)?;
        let output_file = File::create(output)?;

        let mut encoder = XzEncoder::new(output_file, self.preset);
        let original_size = std::io::copy(&mut input_file, &mut encoder)?;

        let output_file = encoder.finish().map_err(|err| Error::CompressionError {
            reason: err.to_string(),
        })?;
        output_file.sync_all()?;

        let compressed_size = std::fs::metadata(output)?.len();
        let ratio = compressed_size as f32 / original_size as f32;

        Ok(CompressionResult {
            original_size,
            compressed_size,
            ratio,
            format: CompressionFormat::Lzma2,
        })
    }

    fn decompress(&self, input: &Path, output: &Path) -> Result<()> {
        let input_file = File::open(input)?;
        let mut decoder = XzDecoder::new(input_file);
        let mut output_file = File::create(output)?;

        std::io::copy(&mut decoder, &mut output_file)?;
        Ok(())
    }

    fn estimate_ratio(&self, _input: &Path) -> Result<f32> {
        Ok(0.35) // LZMA2 suele lograr ratios muy altos
    }
}
