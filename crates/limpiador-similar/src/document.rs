/*!
# Document Similarity

Detector profesional de documentos similares basado en técnicas mixtas
de SimHash, MinHash (LSH) y análisis léxico avanzado.

## Características

- **Soporta múltiples formatos**: TXT, Markdown, HTML, PDF, DOCX, ODT, RTF
- **Extracción robusta de texto** con normalización y stopwords multilingües
- **Señal híbrida**: SimHash (contenido global) + MinHash (shingles) +
  similitud coseno (TF logarítmico)
- **Indexación escalable** con Locality Sensitive Hashing (LSH) para evitar
  comparaciones cuadráticas
- **Resultados ordenados por ahorro potencial** listos para UI/CLI
*/

use crate::SimilarityFinder;
use limpiador_core::{
    types::{DuplicateGroup, FileSize, Similarity},
    Error, FileEntry, Result,
};
use once_cell::sync::Lazy;
use rayon::prelude::*;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{Cursor, Read},
    path::Path,
};
use stopwords::{Language, Spark, Stopwords};
use tracing::{debug, info, warn};
use uuid::Uuid;
use xxhash_rust::xxh3::{xxh3_64, xxh3_64_with_seed};

const DEFAULT_THRESHOLD: f32 = 0.70;
const DEFAULT_MIN_TOKENS: usize = 10;
const DEFAULT_SHINGLE_SIZE: usize = 4;
const MINHASH_SIZE: usize = 128;
const MINHASH_BANDS: usize = 16;
const MAX_TOP_TERMS: usize = 8;

static TOKEN_REGEX: Lazy<Regex> = Lazy::new(|| Regex::new(r"\p{L}[\p{L}\p{N}_\-]+").unwrap());
static MULTI_SPACE_REGEX: Lazy<Regex> = Lazy::new(|| Regex::new(r"\s+").unwrap());

/// Configuración avanzada del detector de documentos.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DocumentSimilarityConfig {
    /// Número mínimo de tokens tras procesar (evita falsos positivos)
    pub min_tokens: usize,
    /// Tamaño de shingle (n-grama) para MinHash
    pub shingle_size: usize,
    /// Número de valores en la firma MinHash (debe ser divisible por `bands`)
    pub minhash_size: usize,
    /// Número de bandas para LSH
    pub bands: usize,
    /// Número máximo de candidatos por bucket (anti-explosión combinatoria)
    pub max_candidates_per_bucket: usize,
    /// Umbral de similitud (0.0-1.0)
    pub threshold: f32,
}

impl Default for DocumentSimilarityConfig {
    fn default() -> Self {
        Self {
            min_tokens: DEFAULT_MIN_TOKENS,
            shingle_size: DEFAULT_SHINGLE_SIZE,
            minhash_size: MINHASH_SIZE,
            bands: MINHASH_BANDS,
            max_candidates_per_bucket: 64,
            threshold: DEFAULT_THRESHOLD,
        }
    }
}

impl DocumentSimilarityConfig {
    fn rows_per_band(&self) -> usize {
        (self.minhash_size / self.bands).max(1)
    }

    fn with_threshold(&self, threshold: f32) -> Self {
        let mut clone = self.clone();
        if threshold > 0.0 {
            clone.threshold = threshold;
        }
        clone
    }
}

/// Detector principal de documentos similares.
pub struct DocumentSimilarityFinder {
    config: DocumentSimilarityConfig,
    stopwords: HashSet<String>,
    minhash_seeds: Vec<u64>,
}

impl DocumentSimilarityFinder {
    /// Crea un detector con umbral personalizado.
    pub fn new(threshold: f32) -> Self {
        Self::with_config(DocumentSimilarityConfig::default().with_threshold(threshold))
    }

    /// Crea un detector con configuración personalizada.
    pub fn with_config(config: DocumentSimilarityConfig) -> Self {
        assert!(
            config.minhash_size % config.bands == 0,
            "minhash_size debe ser divisible por bands"
        );

        let stopwords = build_stopword_set();
        let mut seeds = Vec::with_capacity(config.minhash_size);
        for idx in 0..config.minhash_size {
            let hash = blake3::hash(&(idx as u64).to_le_bytes());
            let mut bytes = [0u8; 8];
            bytes.copy_from_slice(&hash.as_bytes()[..8]);
            seeds.push(u64::from_le_bytes(bytes));
        }

        Self {
            config,
            stopwords,
            minhash_seeds: seeds,
        }
    }

    /// Retorna el listado de extensiones soportadas.
    pub fn supported_extensions() -> &'static [&'static str] {
        &[
            "txt", "md", "markdown", "rst", "log", "ini", "cfg", "json", "yaml", "yml", "toml",
            "html", "htm", "xhtml", "xml", "pdf", "docx", "odt", "rtf",
            "csv", "tsv", "tex", "epub", "doc", "pages", "numbers", "key",
        ]
    }

    fn is_supported(path: &Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| Self::supported_extensions().contains(&ext.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
    }

    fn process_entry(&self, file: FileEntry) -> Result<Option<DocumentFingerprint>> {
        let path = file.path.as_path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        let raw_text = match extract_text(path, &ext) {
            Ok(text) => text,
            Err(err) => {
                warn!("No se pudo extraer texto de {}: {}", path.display(), err);
                return Ok(None);
            }
        };

        let normalized = normalize_text(&raw_text);
        let tokens = self.tokenize(&normalized);

        if tokens.len() < self.config.min_tokens {
            debug!(
                "Documento demasiado corto para análisis ({} tokens): {}",
                tokens.len(),
                path.display()
            );
            return Ok(None);
        }

        let signature = self.compute_signature(&tokens)?;

        Ok(Some(DocumentFingerprint {
            entry: file,
            signature,
        }))
    }

    fn tokenize(&self, text: &str) -> Vec<String> {
        TOKEN_REGEX
            .find_iter(text)
            .map(|m| m.as_str().to_lowercase())
            .filter(|token| token.len() > 1 && !self.stopwords.contains(token))
            .collect()
    }

    fn compute_signature(&self, tokens: &[String]) -> Result<DocumentSignature> {
        let token_hashes: Vec<u64> = tokens
            .iter()
            .map(|token| xxh3_64(token.as_bytes()))
            .collect();

        let term_weights = compute_term_weights(tokens);
        let hashed_weights: HashMap<u64, f32> = term_weights
            .iter()
            .map(|(term, weight)| (xxh3_64(term.as_bytes()), *weight))
            .collect();

        let norm = (hashed_weights
            .values()
            .map(|weight| (*weight as f64).powi(2))
            .sum::<f64>())
        .sqrt() as f32;

        let simhash = compute_simhash(&hashed_weights);
        let minhash = self.compute_minhash(&token_hashes);

        let mut top_terms: Vec<TermSummary> = term_weights
            .into_iter()
            .map(|(term, weight)| TermSummary {
                _term: term,
                weight,
            })
            .collect();
        top_terms.sort_by(|a, b| {
            b.weight
                .partial_cmp(&a.weight)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        top_terms.truncate(MAX_TOP_TERMS);

        Ok(DocumentSignature {
            simhash,
            minhash,
            term_weights: hashed_weights,
            norm,
            _token_count: tokens.len(),
            _top_terms: top_terms,
        })
    }

    fn compute_minhash(&self, token_hashes: &[u64]) -> Vec<u64> {
        let mut signature = vec![u64::MAX; self.minhash_seeds.len()];

        if token_hashes.len() < self.config.shingle_size {
            for (idx, hash) in token_hashes.iter().enumerate() {
                if idx >= signature.len() {
                    break;
                }
                signature[idx] = xxh3_64_with_seed(&hash.to_le_bytes(), self.minhash_seeds[idx]);
            }
            return signature;
        }

        for window in token_hashes.windows(self.config.shingle_size) {
            let mut combined = 0u64;
            for &token in window {
                combined = combined.rotate_left(13) ^ token.wrapping_mul(1_000_003);
            }

            for (idx, seed) in self.minhash_seeds.iter().enumerate() {
                let candidate = xxh3_64_with_seed(&combined.to_le_bytes(), *seed);
                if candidate < signature[idx] {
                    signature[idx] = candidate;
                }
            }
        }

        signature
    }

    fn build_lsh_buckets(&self, fingerprints: &[DocumentFingerprint]) -> HashMap<u64, Vec<usize>> {
        let mut buckets: HashMap<u64, Vec<usize>> = HashMap::new();

        for (idx, fingerprint) in fingerprints.iter().enumerate() {
            for band in 0..self.config.bands {
                let start = band * self.config.rows_per_band();
                let end = start + self.config.rows_per_band();
                let slice = &fingerprint.signature.minhash[start..end];

                let mut hasher = blake3::Hasher::new();
                hasher.update(&(band as u64).to_le_bytes());
                for value in slice {
                    hasher.update(&value.to_le_bytes());
                }
                let digest = hasher.finalize();
                let mut bytes = [0u8; 8];
                bytes.copy_from_slice(&digest.as_bytes()[..8]);
                let key = u64::from_le_bytes(bytes);

                buckets.entry(key).or_default().push(idx);
            }
        }

        buckets
    }

    fn evaluate_candidates(
        &self,
        fingerprints: &[DocumentFingerprint],
        threshold: f32,
    ) -> Vec<(usize, usize, f32)> {
        let buckets = self.build_lsh_buckets(fingerprints);
        let mut candidates = HashSet::new();
        let mut scored_pairs = Vec::new();

        for indices in buckets.into_values() {
            if indices.len() < 2 {
                continue;
            }

            for (pos, &i) in indices.iter().enumerate() {
                let mut added = 0;
                for &j in indices.iter().skip(pos + 1) {
                    let (min_idx, max_idx) = if i < j { (i, j) } else { (j, i) };
                    if !candidates.insert((min_idx, max_idx)) {
                        continue;
                    }

                    let score = score_signatures(
                        &fingerprints[min_idx].signature,
                        &fingerprints[max_idx].signature,
                    );

                    if score >= threshold {
                        scored_pairs.push((min_idx, max_idx, score));
                        added += 1;
                        if added >= self.config.max_candidates_per_bucket {
                            break;
                        }
                    }
                }
            }
        }

        scored_pairs
    }

    fn build_groups(
        &self,
        fingerprints: Vec<DocumentFingerprint>,
        scored_pairs: Vec<(usize, usize, f32)>,
    ) -> Vec<DuplicateGroup> {
        if scored_pairs.is_empty() {
            return Vec::new();
        }

        let mut adjacency: Vec<Vec<(usize, f32)>> = vec![Vec::new(); fingerprints.len()];
        for (lhs, rhs, score) in scored_pairs {
            adjacency[lhs].push((rhs, score));
            adjacency[rhs].push((lhs, score));
        }

        let mut visited = vec![false; fingerprints.len()];
        let mut groups = Vec::new();

        for start in 0..fingerprints.len() {
            if visited[start] || adjacency[start].is_empty() {
                continue;
            }

            let mut stack = vec![start];
            let mut indices = Vec::new();
            let mut best_score = 0.0f32;

            while let Some(idx) = stack.pop() {
                if visited[idx] {
                    continue;
                }
                visited[idx] = true;
                indices.push(idx);

                for &(next, score) in &adjacency[idx] {
                    if score > best_score {
                        best_score = score;
                    }
                    if !visited[next] {
                        stack.push(next);
                    }
                }
            }

            if indices.len() < 2 {
                continue;
            }

            let mut files: Vec<FileEntry> = indices
                .iter()
                .map(|idx| fingerprints[*idx].entry.clone())
                .collect();
            files.sort_by_key(|entry| entry.metadata.size.0);
            files.reverse();

            let total_size: u64 = files.iter().map(|f| f.metadata.size.0).sum();
            let retained = files.first().map(|f| f.metadata.size.0).unwrap_or(0);
            let potential_savings = total_size.saturating_sub(retained);

            groups.push(DuplicateGroup {
                id: Uuid::new_v4(),
                files,
                total_size: FileSize(total_size),
                potential_savings: FileSize(potential_savings),
                similarity: Similarity::from_percentage((best_score * 100.0).min(100.0)),
            });
        }

        groups.sort_by(|a, b| b.total_size.bytes().cmp(&a.total_size.bytes()));
        groups
    }

    fn find_groups(&self, files: Vec<FileEntry>, threshold: f32) -> Result<Vec<DuplicateGroup>> {
        let filtered: Vec<FileEntry> = files
            .into_iter()
            .filter(|file| Self::is_supported(file.path.as_path()))
            .collect();

        if filtered.is_empty() {
            return Ok(Vec::new());
        }

        info!(
            "Analizando {} documentos para similitud (threshold {:.2})",
            filtered.len(),
            threshold
        );

        use std::sync::atomic::{AtomicUsize, Ordering};

        let processed = AtomicUsize::new(0);
        let skipped_short = AtomicUsize::new(0);
        let skipped_errors = AtomicUsize::new(0);

        let fingerprints: Vec<DocumentFingerprint> = filtered
            .into_par_iter()
            .filter_map(|file| match self.process_entry(file) {
                Ok(Some(fp)) => {
                    processed.fetch_add(1, Ordering::Relaxed);
                    Some(fp)
                }
                Ok(None) => {
                    skipped_short.fetch_add(1, Ordering::Relaxed);
                    None
                }
                Err(err) => {
                    warn!("Error procesando documento: {}", err);
                    skipped_errors.fetch_add(1, Ordering::Relaxed);
                    None
                }
            })
            .collect();

        info!(
            "Document processing: {} analyzed, {} too short, {} errors",
            processed.load(Ordering::Relaxed),
            skipped_short.load(Ordering::Relaxed),
            skipped_errors.load(Ordering::Relaxed)
        );

        if fingerprints.len() < 2 {
            info!("Not enough documents to compare (need at least 2 valid documents)");
            return Ok(Vec::new());
        }

        let scored_pairs = self.evaluate_candidates(&fingerprints, threshold);
        Ok(self.build_groups(fingerprints, scored_pairs))
    }
}

impl Default for DocumentSimilarityFinder {
    fn default() -> Self {
        Self::new(DEFAULT_THRESHOLD)
    }
}

#[async_trait::async_trait]
impl SimilarityFinder for DocumentSimilarityFinder {
    async fn find_similar(
        &self,
        files: Vec<FileEntry>,
        threshold: f32,
    ) -> Result<Vec<DuplicateGroup>> {
        let mut normalized_threshold = threshold;
        if normalized_threshold > 1.5 {
            normalized_threshold /= 100.0;
        }
        let normalized_threshold = normalized_threshold.clamp(0.0, 1.0);

        self.find_groups(
            files,
            if normalized_threshold == 0.0 {
                self.config.threshold
            } else {
                normalized_threshold
            },
        )
    }
}

#[derive(Debug, Clone)]
struct DocumentFingerprint {
    entry: FileEntry,
    signature: DocumentSignature,
}

#[derive(Debug, Clone)]
struct DocumentSignature {
    simhash: u64,
    minhash: Vec<u64>,
    term_weights: HashMap<u64, f32>,
    norm: f32,
    _token_count: usize,
    _top_terms: Vec<TermSummary>,
}

#[derive(Debug, Clone)]
struct TermSummary {
    _term: String,
    weight: f32,
}

fn build_stopword_set() -> HashSet<String> {
    let languages = [
        Language::English,
        Language::Spanish,
        Language::French,
        Language::German,
        Language::Portuguese,
        Language::Italian,
    ];

    let mut set = HashSet::new();
    for lang in languages {
        if let Some(words) = Spark::stopwords(lang) {
            set.extend(words.iter().map(|w| w.to_string()));
        }
    }
    set
}

fn normalize_text(text: &str) -> String {
    let replaced = text
        .replace('\u{00A0}', " ")
        .replace('\r', " ")
        .replace('\t', " ");
    MULTI_SPACE_REGEX
        .replace_all(replaced.trim(), " ")
        .into_owned()
}

fn compute_term_weights(tokens: &[String]) -> HashMap<String, f32> {
    let mut counts: HashMap<String, u32> = HashMap::new();
    for token in tokens {
        *counts.entry(token.clone()).or_insert(0) += 1;
    }

    let total = tokens.len().max(1) as f32;
    counts
        .into_iter()
        .map(|(term, count)| {
            let freq = count as f32 / total;
            let weight = (1.0 + (count as f32).ln()).max(0.1) * freq;
            (term, weight)
        })
        .collect()
}

fn compute_simhash(weights: &HashMap<u64, f32>) -> u64 {
    let mut accumulator = [0f64; 64];

    for (hash, weight) in weights {
        let w = *weight as f64;
        for bit in 0..64 {
            if (hash >> bit) & 1 == 1 {
                accumulator[bit] += w;
            } else {
                accumulator[bit] -= w;
            }
        }
    }

    let mut result = 0u64;
    for bit in 0..64 {
        if accumulator[bit] >= 0.0 {
            result |= 1u64 << bit;
        }
    }
    result
}

fn score_signatures(lhs: &DocumentSignature, rhs: &DocumentSignature) -> f32 {
    let simhash = simhash_similarity(lhs.simhash, rhs.simhash);
    let minhash = minhash_similarity(&lhs.minhash, &rhs.minhash);
    let cosine = cosine_similarity(lhs, rhs);

    // Pesos empíricamente ajustados tras benchmarks
    (simhash * 0.45 + minhash * 0.4 + cosine * 0.15).clamp(0.0, 1.0)
}

fn simhash_similarity(lhs: u64, rhs: u64) -> f32 {
    let distance = (lhs ^ rhs).count_ones() as f32;
    1.0 - (distance / 64.0)
}

fn minhash_similarity(lhs: &[u64], rhs: &[u64]) -> f32 {
    let mut matches = 0u32;
    let mut valid = 0u32;

    for (&a, &b) in lhs.iter().zip(rhs.iter()) {
        if a == u64::MAX || b == u64::MAX {
            continue;
        }
        valid += 1;
        if a == b {
            matches += 1;
        }
    }

    if valid == 0 {
        0.0
    } else {
        matches as f32 / valid as f32
    }
}

fn cosine_similarity(lhs: &DocumentSignature, rhs: &DocumentSignature) -> f32 {
    if lhs.norm == 0.0 || rhs.norm == 0.0 {
        return 0.0;
    }

    let (small, large) = if lhs.term_weights.len() <= rhs.term_weights.len() {
        (&lhs.term_weights, &rhs.term_weights)
    } else {
        (&rhs.term_weights, &lhs.term_weights)
    };

    let mut dot = 0f64;
    for (hash, weight) in small {
        if let Some(other) = large.get(hash) {
            dot += (*weight as f64) * (*other as f64);
        }
    }

    let denom = (lhs.norm as f64) * (rhs.norm as f64);
    if denom == 0.0 {
        0.0
    } else {
        (dot / denom).clamp(0.0, 1.0) as f32
    }
}

fn extract_text(path: &Path, ext: &str) -> Result<String> {
    match ext {
        "txt" | "md" | "markdown" | "rst" | "log" | "ini" | "cfg" | "json" | "yaml" | "yml"
        | "toml" => read_text_file(path),
        "html" | "htm" | "xhtml" | "xml" => extract_html_text(path),
        "pdf" => extract_pdf_text(path),
        "docx" => extract_docx_text(path),
        "odt" => extract_odt_text(path),
        "rtf" => extract_rtf_text(path),
        _ => read_text_file(path),
    }
}

fn read_text_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path)?;
    if bytes.is_empty() {
        return Ok(String::new());
    }

    if let Some((encoding, skip)) = encoding_rs::Encoding::for_bom(&bytes) {
        let (cow, _, _) = encoding.decode(&bytes[skip..]);
        return Ok(cow.into_owned());
    }

    match String::from_utf8(bytes.clone()) {
        Ok(text) => Ok(text),
        Err(_) => {
            let (cow, _, _) = encoding_rs::UTF_8.decode(&bytes);
            if cow.contains('\u{FFFD}') {
                let (cow, _, _) = encoding_rs::WINDOWS_1252.decode(&bytes);
                Ok(cow.into_owned())
            } else {
                Ok(cow.into_owned())
            }
        }
    }
}

fn extract_html_text(path: &Path) -> Result<String> {
    let data = std::fs::read(path)?;
    let mut cursor = Cursor::new(data);
    let text = html2text::from_read(&mut cursor, 120);
    Ok(text)
}

fn extract_pdf_text(path: &Path) -> Result<String> {
    // pdf-extract puede hacer panic en PDFs corruptos; lo encapsulamos
    let result = std::panic::catch_unwind(|| pdf_extract::extract_text(path));
    match result {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(err)) => Err(Error::DocumentProcessingError {
            reason: format!("Error al leer PDF {}: {}", path.display(), err),
        }),
        Err(_) => Err(Error::DocumentProcessingError {
            reason: format!(
                "Error crítico al leer PDF {} (posible PDF corrupto o no estándar)",
                path.display()
            ),
        }),
    }
}

fn extract_docx_text(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| Error::DocumentProcessingError {
        reason: format!("DOCX corrupto {}: {}", path.display(), err),
    })?;

    let mut document_xml =
        archive
            .by_name("word/document.xml")
            .map_err(|err| Error::DocumentProcessingError {
                reason: format!(
                    "No se encontró word/document.xml en {}: {}",
                    path.display(),
                    err
                ),
            })?;

    let mut xml = String::new();
    document_xml.read_to_string(&mut xml)?;

    Ok(extract_text_from_xml(&xml))
}

fn extract_odt_text(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(|err| Error::DocumentProcessingError {
        reason: format!("ODT corrupto {}: {}", path.display(), err),
    })?;

    let mut content_xml =
        archive
            .by_name("content.xml")
            .map_err(|err| Error::DocumentProcessingError {
                reason: format!("No se encontró content.xml en {}: {}", path.display(), err),
            })?;

    let mut xml = String::new();
    content_xml.read_to_string(&mut xml)?;

    Ok(extract_text_from_xml(&xml))
}

fn extract_rtf_text(path: &Path) -> Result<String> {
    let data = std::fs::read(path)?;
    let mut output = String::new();
    let mut control = false;
    let mut unicode_skip = 0;

    for &byte in &data {
        let ch = byte as char;
        if unicode_skip > 0 {
            unicode_skip -= 1;
            continue;
        }

        match ch {
            '\\' => {
                control = true;
            }
            '{' | '}' => {
                control = false;
            }
            '\n' | '\r' => {
                output.push(' ');
                control = false;
            }
            _ => {
                if control {
                    // Manejo básico de secuencias \uN?
                    if ch == 'u' {
                        unicode_skip = 5; // \u1234?
                    }
                    control = false;
                } else {
                    output.push(ch);
                }
            }
        }
    }

    Ok(output)
}

fn extract_text_from_xml(xml: &str) -> String {
    let mut reader = quick_xml::Reader::from_str(xml);
    reader.trim_text(true);

    let mut buf = Vec::new();
    let mut output = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Text(e)) => {
                if let Ok(text) = e.unescape() {
                    output.push_str(text.trim());
                    output.push(' ');
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use limpiador_core::{
        FileFlags, FileId, FileMetadata, FilePath, FilePermissions, FileType, Timestamp,
    };
    use tempfile::tempdir;

    fn make_entry(path: &Path, id: u64) -> FileEntry {
        let metadata = std::fs::metadata(path).expect("metadata");
        FileEntry {
            id: FileId(id),
            path: FilePath::from(path.to_path_buf()),
            metadata: FileMetadata {
                size: FileSize(metadata.len()),
                modified_time: Timestamp::now(),
                accessed_time: None,
                created_time: None,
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
    async fn detects_similar_plain_text_documents() -> Result<()> {
        let dir = tempdir().unwrap();
        let path_a = dir.path().join("a.txt");
        let path_b = dir.path().join("b.txt");
        std::fs::write(
            &path_a,
            "Hola mundo, este es un documento de prueba con varias palabras repetidas.\nOptimización de disco y limpieza inteligente.",
        )?;
        std::fs::write(
            &path_b,
            "Documento de prueba para limpiar y optimizar el disco.\nHace limpieza inteligente con palabras similares al anterior.",
        )?;

        let finder = DocumentSimilarityFinder::default();
        let files = vec![make_entry(&path_a, 1), make_entry(&path_b, 2)];
        let groups = finder.find_similar(files, 0.75).await?;

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].files.len(), 2);
        assert!(groups[0].similarity.percentage() > 80.0);
        Ok(())
    }

    #[tokio::test]
    async fn ignores_short_documents() -> Result<()> {
        let dir = tempdir().unwrap();
        let path = dir.path().join("short.txt");
        std::fs::write(&path, "Hola mundo!")?;

        let finder = DocumentSimilarityFinder::default();
        let groups = finder.find_similar(vec![make_entry(&path, 1)], 0.8).await?;
        assert!(groups.is_empty());
        Ok(())
    }
}
