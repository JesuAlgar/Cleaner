/*!
# Limpiador GUI

Portal gráfico multiplataforma construido con Tauri que orquesta los motores
de indexación, duplicados, similitudes y limpieza de Limpiador.
*/

#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use std::{
    collections::{HashMap, HashSet},
    fs,
    future::Future,
    panic::AssertUnwindSafe,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    sync::Arc,
    time::Instant,
};

use bytesize::ByteSize;
use chrono::{DateTime, Utc};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{async_runtime, State};
use tokio::sync::RwLock;
use tracing::{error, warn};

use limpiador_analytics::{AdvancedSearchFilter, AdvancedSearcher, AnalyticsEngine};
use limpiador_audio::{AudioSimilarityConfig, AudioSimilarityFinder};
use limpiador_batch::{BatchOperation, BatchProcessor};
use limpiador_cleaner::{CleanCategory, CleanOptions, CleanableFile, Cleaner, CleanerEngine};
use limpiador_compress::{create_compressor, CompressionAnalyzer, CompressionAnalyzerConfig};
use limpiador_core::{
    config::CompressionFormat, types::DuplicateGroup, Error as CoreError, FileEntry, FileSize,
    Result as CoreResult,
};
use limpiador_dedup::exact::{DuplicateFinderConfig, ExactDuplicateFinder};
use limpiador_dedup::DuplicateFinder;
use limpiador_indexer::Scanner;
use limpiador_rules::RuleEngine;
use limpiador_security::{QuarantineEntry, QuarantineManager};
use limpiador_similar::{DocumentSimilarityFinder, ImageSimilarityFinder, SimilarityFinder};
use limpiador_usage::{UsageAnalyzer, UsageAnalyzerConfig};
use uuid::Uuid;

#[derive(Debug, Clone)]
struct ScanSnapshot {
    root: PathBuf,
    files: Vec<FileEntry>,
    total_size: u64,
    scanned_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct GuiSettings {
    duplicate_min_size_mb: u64,
    auto_quarantine: bool,
    verify_before_restore: bool,
    quarantine_dir: PathBuf,
    auto_purge_days: u32,
}

impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            duplicate_min_size_mb: 10,
            auto_quarantine: false,
            verify_before_restore: true,
            quarantine_dir: default_quarantine_dir(),
            auto_purge_days: 30,
        }
    }
}

struct AppState {
    snapshot: RwLock<Option<ScanSnapshot>>,
    duplicate_groups: RwLock<Vec<DuplicateGroup>>,
    document_groups: RwLock<Vec<DuplicateGroup>>,
    image_groups: RwLock<Vec<DuplicateGroup>>,
    audio_groups: RwLock<Vec<DuplicateGroup>>,
    clean_preview: RwLock<Vec<CleanableFile>>,
    settings: RwLock<GuiSettings>,
    cancel_flag: Arc<AtomicBool>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            snapshot: RwLock::new(None),
            duplicate_groups: RwLock::new(Vec::new()),
            document_groups: RwLock::new(Vec::new()),
            image_groups: RwLock::new(Vec::new()),
            audio_groups: RwLock::new(Vec::new()),
            clean_preview: RwLock::new(Vec::new()),
            settings: RwLock::new(GuiSettings::default()),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }
}

fn default_quarantine_dir() -> PathBuf {
    if let Some(mut base) = dirs::data_dir() {
        base.push("limpiador");
        base.push("quarantine");
        base
    } else if let Some(mut home) = dirs::home_dir() {
        home.push(".limpiador");
        home.push("quarantine");
        home
    } else {
        PathBuf::from(".limpiador/quarantine")
    }
}

fn create_quarantine_manager(
    settings: &GuiSettings,
    override_days: Option<u32>,
) -> QuarantineManager {
    let days = override_days.unwrap_or(settings.auto_purge_days);
    QuarantineManager::new(settings.quarantine_dir.clone(), days)
}

fn recompute_group_metrics(group: &mut DuplicateGroup) {
    group
        .files
        .sort_by(|a, b| b.metadata.size.0.cmp(&a.metadata.size.0));
    let total_size: u64 = group.files.iter().map(|f| f.metadata.size.0).sum();
    group.total_size = FileSize(total_size);
    let keeper = group.files.first().map(|f| f.metadata.size.0).unwrap_or(0);
    group.potential_savings = FileSize(total_size.saturating_sub(keeper));
}

#[derive(Debug, Deserialize)]
struct ScanRequest {
    path: String,
    incremental: bool,
}

#[derive(Debug, Serialize)]
struct ScanResponse {
    files_found: usize,
    total_size_bytes: u64,
    total_size_human: String,
    duration_ms: u64,
    scanned_path: String,
    tree: Option<FileTreeNode>,
}

#[derive(Debug, Serialize, Clone)]
struct FileTreeNode {
    name: String,
    path: String,
    is_dir: bool,
    size: u64,
    size_human: String,
    file_count: usize,
    children: Vec<FileTreeNode>,
}

#[derive(Debug, Deserialize)]
struct DuplicateRequest {
    path: String,
    min_size_mb: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct SimilarDocumentsRequest {
    path: String,
    threshold: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct SimilarImagesRequest {
    path: String,
    threshold: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct SimilarAudioRequest {
    path: String,
    threshold: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct CompressionAnalysisRequest {
    min_file_size: Option<u64>,
    min_days_old: Option<u32>,
    min_savings_ratio: Option<f32>,
}

#[derive(Debug, Deserialize)]
struct CompressFileRequest {
    file_path: String,
    format: String,
    preserve_original: Option<bool>,
}

#[derive(Debug, Serialize)]
struct Stats {
    total_files: u64,
    total_size_bytes: u64,
    total_size_human: String,
    duplicate_groups: usize,
    duplicate_files: u64,
    potential_savings_bytes: u64,
    potential_savings_human: String,
    document_groups: usize,
    image_groups: usize,
    audio_groups: usize,
    quarantine_entries: usize,
    default_duplicate_min_size_mb: u64,
    auto_quarantine_enabled: bool,
    last_scanned_path: Option<String>,
    last_scanned_at: Option<String>,
}

#[derive(Debug, Deserialize)]
struct UsageAnalysisRequest {
    unused_days_threshold: Option<u32>,
    min_size_for_archival: Option<u64>,
    top_results_limit: Option<usize>,
}

// ============================================================================
// Dev Mode Types
// ============================================================================

/// Language patterns for dev artifact detection
fn get_dev_language_patterns() -> Vec<DevLanguage> {
    vec![
        DevLanguage {
            id: "typescript_js".to_string(),
            name: "TypeScript / JavaScript".to_string(),
            patterns: vec![
                "node_modules".to_string(),
                ".next".to_string(),
                ".turbo".to_string(),
                ".yarn".to_string(),
                ".svelte-kit".to_string(),
                ".angular".to_string(),
                ".parcel-cache".to_string(),
                "dist".to_string(),
                ".nuxt".to_string(),
                ".output".to_string(),
                ".cache".to_string(),
                "coverage".to_string(),
            ],
        },
        DevLanguage {
            id: "rust".to_string(),
            name: "Rust".to_string(),
            patterns: vec!["target".to_string()],
        },
        DevLanguage {
            id: "python".to_string(),
            name: "Python".to_string(),
            patterns: vec![
                ".venv".to_string(),
                "venv".to_string(),
                "__pycache__".to_string(),
                ".python-version".to_string(),
                ".pytest_cache".to_string(),
                ".mypy_cache".to_string(),
                ".tox".to_string(),
                "*.egg-info".to_string(),
            ],
        },
        DevLanguage {
            id: "java".to_string(),
            name: "Java / Kotlin".to_string(),
            patterns: vec![
                "build".to_string(),
                ".gradle".to_string(),
                ".m2".to_string(),
                ".idea".to_string(),
            ],
        },
        DevLanguage {
            id: "go".to_string(),
            name: "Go".to_string(),
            patterns: vec![
                "vendor".to_string(),
                "go/pkg".to_string(),
                ".go/pkg/mod".to_string(),
            ],
        },
        DevLanguage {
            id: "dotnet".to_string(),
            name: ".NET / C#".to_string(),
            patterns: vec!["bin".to_string(), "obj".to_string(), "packages".to_string()],
        },
        DevLanguage {
            id: "php".to_string(),
            name: "PHP".to_string(),
            patterns: vec!["vendor".to_string()],
        },
        DevLanguage {
            id: "ruby".to_string(),
            name: "Ruby".to_string(),
            patterns: vec![".bundle".to_string(), "vendor/bundle".to_string()],
        },
    ]
}

#[derive(Debug, Serialize, Clone)]
struct DevLanguage {
    id: String,
    name: String,
    patterns: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct DevArtifactRequest {
    languages: Vec<String>,
}

#[derive(Debug, Serialize)]
struct DevArtifact {
    path: String,
    size_bytes: u64,
    size_human: String,
    file_count: usize,
    language: String,
    pattern_matched: String,
    last_modified: Option<String>,
}

#[derive(Debug, Serialize)]
struct DevArtifactResponse {
    artifacts: Vec<DevArtifact>,
    total_size_bytes: u64,
    total_size_human: String,
    total_count: usize,
}

#[derive(Debug, Deserialize)]
struct DeleteDevArtifactRequest {
    path: String,
    dry_run: bool,
}

#[derive(Debug, Serialize)]
struct DeleteDevArtifactResponse {
    success: bool,
    deleted_size_bytes: u64,
    deleted_size_human: String,
    deleted_files: usize,
    message: String,
}

#[derive(Debug, Serialize)]
struct GroupSummary {
    id: String,
    category: String,
    similarity_pct: f32,
    total_size_bytes: u64,
    total_size_human: String,
    potential_savings_bytes: u64,
    potential_savings_human: String,
    files: Vec<FileSummary>,
}

#[derive(Debug, Serialize)]
struct SimilarityAnalysisResponse {
    groups: Vec<GroupSummary>,
    stats: SimilarityStats,
}

#[derive(Debug, Serialize)]
struct SimilarityStats {
    files_scanned: usize,
    files_processed: usize,
    files_skipped: usize,
    groups_found: usize,
    threshold_used: f32,
}

#[derive(Debug, Serialize)]
struct FileSummary {
    path: String,
    size_bytes: u64,
    size_human: String,
    modified_at: Option<String>,
}

#[derive(Debug, Serialize)]
struct QuarantineEntrySummary {
    id: String,
    original_path: String,
    quarantined_at: String,
    size_bytes: u64,
    size_human: String,
    reason: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct SystemInfo {
    os: String,
    version: String,
    hostname: String,
}

#[derive(Debug, Deserialize)]
struct ResolveDuplicatesRequest {
    group_id: String,
    action: DuplicateResolutionAction,
    file_paths: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
enum DuplicateResolutionAction {
    Delete,
    Quarantine,
}

#[derive(Debug, Serialize)]
struct ResolveDuplicatesResponse {
    deleted: usize,
    quarantined: usize,
    warnings: Vec<String>,
    updated_group: Option<GroupSummary>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SettingsPayload {
    duplicate_min_size_mb: u64,
    auto_quarantine: bool,
    verify_before_restore: bool,
    quarantine_dir: PathBuf,
    auto_purge_days: u32,
}

#[derive(Debug, Deserialize)]
struct UpdateSettingsRequest {
    duplicate_min_size_mb: Option<u64>,
    auto_quarantine: Option<bool>,
    verify_before_restore: Option<bool>,
    quarantine_dir: Option<PathBuf>,
    auto_purge_days: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct RestoreQuarantineRequest {
    id: String,
    verify: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct PurgeQuarantineRequest {
    older_than_days: Option<u32>,
}

fn to_human(size: u64) -> String {
    ByteSize(size).to_string()
}

impl FileSummary {
    fn from_entry(entry: &FileEntry) -> Self {
        let modified = entry
            .metadata
            .modified_time
            .to_datetime()
            .map(|dt| dt.to_rfc3339());

        Self {
            path: entry.path.as_path().display().to_string(),
            size_bytes: entry.metadata.size.0,
            size_human: to_human(entry.metadata.size.0),
            modified_at: modified,
        }
    }
}

impl QuarantineEntrySummary {
    fn from_entry(entry: &QuarantineEntry) -> Self {
        Self {
            id: entry.id.to_string(),
            original_path: entry.original_path.display().to_string(),
            quarantined_at: entry.quarantined_at.to_rfc3339(),
            size_bytes: entry.size,
            size_human: to_human(entry.size),
            reason: entry.reason.clone(),
        }
    }
}

impl From<&GuiSettings> for SettingsPayload {
    fn from(settings: &GuiSettings) -> Self {
        Self {
            duplicate_min_size_mb: settings.duplicate_min_size_mb,
            auto_quarantine: settings.auto_quarantine,
            verify_before_restore: settings.verify_before_restore,
            quarantine_dir: settings.quarantine_dir.clone(),
            auto_purge_days: settings.auto_purge_days,
        }
    }
}

impl GroupSummary {
    fn from_duplicate_group(group: &DuplicateGroup, category: &str) -> Self {
        let total_size = group.total_size.bytes();
        let potential = group.potential_savings.bytes();
        let files = group
            .files
            .iter()
            .map(FileSummary::from_entry)
            .collect::<Vec<_>>();

        Self {
            id: group.id.to_string(),
            category: category.to_string(),
            similarity_pct: group.similarity.percentage(),
            total_size_bytes: total_size,
            total_size_human: to_human(total_size),
            potential_savings_bytes: potential,
            potential_savings_human: to_human(potential),
            files,
        }
    }
}

async fn perform_scan(path: PathBuf, cancel: Arc<AtomicBool>) -> CoreResult<ScanSnapshot> {
    tauri::async_runtime::spawn_blocking(move || {
        let scanner = Scanner::new();
        let files = scanner.scan_with_cancel(&path, Some(&cancel))?;
        let total_size = files.iter().map(|entry| entry.metadata.size.0).sum();

        Ok(ScanSnapshot {
            root: path,
            files,
            total_size,
            scanned_at: Utc::now(),
        })
    })
    .await
    .map_err(|err| CoreError::Other(format!("Error interno al escanear: {err}")))?
}

fn build_file_tree(root_path: &Path, files: &[FileEntry]) -> Option<FileTreeNode> {
    use std::collections::{HashMap, HashSet};

    if files.is_empty() {
        return None;
    }

    // Agrupar archivos por directorio
    let mut dir_contents: HashMap<PathBuf, Vec<&FileEntry>> = HashMap::new();
    let mut all_dirs: HashSet<PathBuf> = HashSet::new();

    for file in files {
        if let Some(parent) = file.path.as_path().parent() {
            dir_contents
                .entry(parent.to_path_buf())
                .or_default()
                .push(file);

            // Registrar todos los directorios en la jerarquía
            let mut current = parent;
            while current.starts_with(root_path) {
                all_dirs.insert(current.to_path_buf());
                if let Some(parent) = current.parent() {
                    current = parent;
                } else {
                    break;
                }
            }
        }
    }

    fn build_node(
        path: &Path,
        dir_contents: &HashMap<PathBuf, Vec<&FileEntry>>,
        all_dirs: &HashSet<PathBuf>,
    ) -> FileTreeNode {
        let mut children = Vec::new();
        let mut total_size = 0u64;
        let mut file_count = 0usize;

        // Encontrar subdirectorios directos
        let mut subdirs: HashSet<PathBuf> = HashSet::new();
        for dir in all_dirs {
            if let Some(parent) = dir.parent() {
                if parent == path && dir != path {
                    subdirs.insert(dir.clone());
                }
            }
        }

        // Agregar subdirectorios
        for subdir in subdirs {
            let child = build_node(&subdir, dir_contents, all_dirs);
            total_size += child.size;
            file_count += child.file_count;
            children.push(child);
        }

        // Agregar archivos directos de este directorio
        if let Some(files) = dir_contents.get(path) {
            for file in files {
                total_size += file.metadata.size.0;
                file_count += 1;

                children.push(FileTreeNode {
                    name: file
                        .path
                        .as_path()
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("unknown")
                        .to_string(),
                    path: file.path.as_path().display().to_string(),
                    is_dir: false,
                    size: file.metadata.size.0,
                    size_human: to_human(file.metadata.size.0),
                    file_count: 1,
                    children: Vec::new(),
                });
            }
        }

        // Ordenar: carpetas primero, luego archivos
        children.sort_by(|a, b| match (a.is_dir, b.is_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        });

        // Limitar a 100 elementos por directorio
        if children.len() > 100 {
            children.truncate(100);
        }

        FileTreeNode {
            name: path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path.to_str().unwrap_or("root"))
                .to_string(),
            path: path.display().to_string(),
            is_dir: true,
            size: total_size,
            size_human: to_human(total_size),
            file_count,
            children,
        }
    }

    Some(build_node(root_path, &dir_contents, &all_dirs))
}

async fn ensure_snapshot(state: &AppState, path: &Path) -> Result<(), String> {
    let needs_scan = {
        let guard = state.snapshot.read().await;
        match guard.as_ref() {
            Some(snapshot) => snapshot.root != path,
            None => true,
        }
    };

    if needs_scan {
        let snapshot = perform_scan(path.to_path_buf(), state.cancel_flag.clone())
            .await
            .map_err(|err| err.to_string())?;

        {
            let mut guard = state.snapshot.write().await;
            *guard = Some(snapshot);
        }

        state.duplicate_groups.write().await.clear();
        state.document_groups.write().await.clear();
        state.image_groups.write().await.clear();
        state.audio_groups.write().await.clear();
    }

    Ok(())
}

async fn run_similarity_task<Task, Fut>(
    task: Task,
    context: &'static str,
) -> Result<Vec<DuplicateGroup>, String>
where
    Task: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = CoreResult<Vec<DuplicateGroup>>> + Send + 'static,
{
    let join_result = async_runtime::spawn_blocking(move || {
        std::panic::catch_unwind(AssertUnwindSafe(|| async_runtime::block_on(task())))
    })
    .await;

    let guarded = match join_result {
        Ok(value) => value,
        Err(err) => {
            error!("Similarity task for {} failed to join: {}", context, err);
            return Err(format!(
                "No se pudo completar el análisis de {} similares.",
                context
            ));
        }
    };

    let future_result = match guarded {
        Ok(output) => output,
        Err(panic) => {
            if let Some(message) = panic.downcast_ref::<&str>() {
                error!("Similarity task for {} panicked: {}", context, message);
            } else if let Some(message) = panic.downcast_ref::<String>() {
                error!("Similarity task for {} panicked: {}", context, message);
            } else {
                error!("Similarity task for {} panicked.", context);
            }
            return Err(format!(
                "Se produjo un error interno analizando {} similares.",
                context
            ));
        }
    };

    future_result.map_err(|err| err.to_string())
}

fn compile_wildcard_filters(filter: &str) -> Result<Vec<Regex>, String> {
    let patterns: Vec<&str> = filter
        .split(',')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .collect();

    if patterns.is_empty() {
        return Ok(Vec::new());
    }

    patterns
        .into_iter()
        .map(|pattern| {
            let normalized = pattern.replace('\\', "/");
            let mut regex = String::from("^");
            let mut buffer = String::new();

            for ch in normalized.chars() {
                match ch {
                    '*' => {
                        if !buffer.is_empty() {
                            regex.push_str(&regex::escape(&buffer));
                            buffer.clear();
                        }
                        regex.push_str(".*");
                    }
                    '?' => {
                        if !buffer.is_empty() {
                            regex.push_str(&regex::escape(&buffer));
                            buffer.clear();
                        }
                        regex.push('.');
                    }
                    _ => buffer.push(ch),
                }
            }

            if !buffer.is_empty() {
                regex.push_str(&regex::escape(&buffer));
            }

            regex.push('$');

            RegexBuilder::new(&regex)
                .case_insensitive(true)
                .build()
                .map_err(|err| format!("Patrón inválido '{pattern}': {err}"))
        })
        .collect()
}

#[tauri::command]
async fn scan_directory(
    state: State<'_, AppState>,
    request: ScanRequest,
) -> Result<ScanResponse, String> {
    let path = PathBuf::from(&request.path);
    let timer = Instant::now();
    state.cancel_flag.store(false, Ordering::Relaxed);

    let snapshot = perform_scan(path.clone(), state.cancel_flag.clone())
        .await
        .map_err(|err| err.to_string())?;

    let files_found = snapshot.files.len();
    let total_size = snapshot.total_size;

    let tree = build_file_tree(&path, &snapshot.files);

    {
        let mut guard = state.snapshot.write().await;
        *guard = Some(snapshot);
    }
    state.duplicate_groups.write().await.clear();
    state.document_groups.write().await.clear();
    state.image_groups.write().await.clear();
    state.audio_groups.write().await.clear();

    // Mide la duraci��n real incluyendo el armado del tree y la escritura de estado
    let duration_ms = timer.elapsed().as_millis() as u64;

    Ok(ScanResponse {
        files_found,
        total_size_bytes: total_size,
        total_size_human: to_human(total_size),
        duration_ms,
        scanned_path: path.display().to_string(),
        tree,
    })
}

#[tauri::command]
async fn find_duplicates(
    state: State<'_, AppState>,
    request: DuplicateRequest,
) -> Result<Vec<GroupSummary>, String> {
    let path = PathBuf::from(&request.path);
    state.cancel_flag.store(false, Ordering::Relaxed);
    ensure_snapshot(&state, &path).await?;

    let default_min_size = {
        let guard = state.settings.read().await;
        guard.duplicate_min_size_mb
    };

    let min_size_mb = request.min_size_mb.unwrap_or(default_min_size).max(1);
    let min_bytes = min_size_mb * 1_048_576;

    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;
    let files: Vec<_> = snapshot
        .files
        .iter()
        .cloned()
        .filter(|f| f.metadata.size.0 >= min_bytes)
        .collect();
    drop(snapshot_guard);

    if files.is_empty() {
        return Ok(Vec::new());
    }

    let mut config = DuplicateFinderConfig::default();
    config.min_file_size = min_bytes;
    let finder = ExactDuplicateFinder::with_config(config);
    let groups = finder
        .find_duplicates(files)
        .await
        .map_err(|err| err.to_string())?;

    let summaries: Vec<GroupSummary> = groups
        .iter()
        .map(|group| GroupSummary::from_duplicate_group(group, "duplicates"))
        .collect();

    {
        let mut guard = state.duplicate_groups.write().await;
        *guard = groups;
    }

    Ok(summaries)
}

#[tauri::command]
async fn list_duplicate_groups(state: State<'_, AppState>) -> Result<Vec<GroupSummary>, String> {
    let guard = state.duplicate_groups.read().await;
    Ok(guard
        .iter()
        .map(|group| GroupSummary::from_duplicate_group(group, "duplicates"))
        .collect())
}

#[tauri::command]
async fn resolve_duplicate_group(
    state: State<'_, AppState>,
    request: ResolveDuplicatesRequest,
) -> Result<ResolveDuplicatesResponse, String> {
    if request.file_paths.is_empty() {
        return Err("Debes seleccionar al menos un archivo".to_string());
    }

    let group_id = Uuid::parse_str(&request.group_id)
        .map_err(|_| "Identificador de grupo inválido".to_string())?;
    let settings = { state.settings.read().await.clone() };

    let selected_files = {
        let guard = state.duplicate_groups.read().await;
        let group = guard
            .iter()
            .find(|g| g.id == group_id)
            .cloned()
            .ok_or_else(|| "Grupo no encontrado".to_string())?;

        let mut map: HashMap<String, FileEntry> = HashMap::new();
        for file in &group.files {
            map.insert(file.path.as_path().display().to_string(), file.clone());
        }

        let mut selected = Vec::new();
        for path in &request.file_paths {
            if let Some(entry) = map.get(path) {
                selected.push(entry.clone());
            } else {
                return Err(format!("Archivo fuera del grupo: {}", path));
            }
        }

        selected
    };

    let mut deleted = 0usize;
    let mut quarantined = 0usize;
    let mut warnings = Vec::new();
    let mut processed_paths: HashSet<PathBuf> = HashSet::new();

    for file in &selected_files {
        let path_buf = file.path.as_path().to_path_buf();
        match request.action {
            DuplicateResolutionAction::Delete => match fs::remove_file(&path_buf) {
                Ok(_) => {
                    processed_paths.insert(path_buf);
                    deleted += 1;
                }
                Err(err) => warnings.push(format!(
                    "No se pudo eliminar {}: {}",
                    file.path.as_path().display(),
                    err
                )),
            },
            DuplicateResolutionAction::Quarantine => {
                let manager = create_quarantine_manager(&settings, None);
                match manager
                    .quarantine(file, "Duplicado gestionado desde GUI".to_string())
                    .await
                {
                    Ok(_) => match fs::remove_file(&path_buf) {
                        Ok(_) => {
                            processed_paths.insert(path_buf);
                            quarantined += 1;
                        }
                        Err(err) => warnings.push(format!(
                            "Archivo en cuarentena pero no se pudo eliminar {}: {}",
                            file.path.as_path().display(),
                            err
                        )),
                    },
                    Err(err) => warnings.push(format!(
                        "No se pudo mover a cuarentena {}: {}",
                        file.path.as_path().display(),
                        err
                    )),
                }
            }
        }
    }

    let mut updated_group = None;
    if !processed_paths.is_empty() {
        let mut guard = state.duplicate_groups.write().await;
        if let Some(pos) = guard.iter().position(|g| g.id == group_id) {
            if let Some(group) = guard.get_mut(pos) {
                group
                    .files
                    .retain(|file| !processed_paths.contains(file.path.as_path()));
                if group.files.len() <= 1 {
                    guard.remove(pos);
                } else {
                    recompute_group_metrics(group);
                    updated_group = Some(GroupSummary::from_duplicate_group(group, "duplicates"));
                }
            }
        }
    }

    Ok(ResolveDuplicatesResponse {
        deleted,
        quarantined,
        warnings,
        updated_group,
    })
}

#[derive(Debug, Serialize)]
struct PurgeQuarantineResponse {
    purged: usize,
}

#[tauri::command]
async fn list_quarantine_entries(
    state: State<'_, AppState>,
) -> Result<Vec<QuarantineEntrySummary>, String> {
    let settings = state.settings.read().await.clone();
    let manager = create_quarantine_manager(&settings, None);
    let entries = manager.list_all().map_err(|err| err.to_string())?;
    Ok(entries
        .iter()
        .map(QuarantineEntrySummary::from_entry)
        .collect())
}

#[tauri::command]
async fn restore_quarantine_entry(
    state: State<'_, AppState>,
    request: RestoreQuarantineRequest,
) -> Result<(), String> {
    let id = Uuid::parse_str(&request.id).map_err(|_| "Identificador inválido".to_string())?;
    let settings = state.settings.read().await.clone();
    let manager = create_quarantine_manager(&settings, None);
    let entries = manager.list_all().map_err(|err| err.to_string())?;
    let entry = entries
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| "Entrada no encontrada".to_string())?;

    let verify = request.verify.unwrap_or(settings.verify_before_restore);
    manager
        .restore(&entry, verify)
        .await
        .map_err(|err| err.to_string())
}

#[tauri::command]
async fn purge_quarantine(
    state: State<'_, AppState>,
    request: PurgeQuarantineRequest,
) -> Result<PurgeQuarantineResponse, String> {
    let settings = state.settings.read().await.clone();
    let manager = create_quarantine_manager(&settings, request.older_than_days);
    let purged = manager.purge_old().await.map_err(|err| err.to_string())?;

    Ok(PurgeQuarantineResponse {
        purged: purged.len(),
    })
}

#[tauri::command]
async fn open_file_location(path: String) -> Result<(), String> {
    if path.trim().is_empty() {
        return Err("Ruta de archivo vacía".to_string());
    }

    let file_path = PathBuf::from(path.trim());

    let target_path = match tokio::fs::metadata(&file_path).await {
        Ok(metadata) => {
            if metadata.is_dir() {
                file_path.clone()
            } else {
                file_path.parent().map(Path::to_path_buf).ok_or_else(|| {
                    "No se pudo determinar la carpeta contenedora del archivo.".to_string()
                })?
            }
        }
        Err(err) => {
            error!("No se pudo obtener metadata de {:?}: {}", file_path, err);
            file_path.parent().map(Path::to_path_buf).ok_or_else(|| {
                "No se pudo determinar la carpeta contenedora del archivo.".to_string()
            })?
        }
    };

    if tokio::fs::metadata(&target_path).await.is_err() {
        return Err("La carpeta de destino no existe o no es accesible.".to_string());
    }

    let target_string = target_path
        .to_str()
        .ok_or_else(|| "La ruta de destino contiene caracteres no compatibles.".to_string())?
        .to_string();

    async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("explorer").arg(&target_string).spawn();
        }
        #[cfg(target_os = "macos")]
        {
            let _ = Command::new("open").arg(&target_string).spawn();
        }
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        {
            let _ = Command::new("xdg-open").arg(&target_string).spawn();
        }
    })
    .await
    .map_err(|err| {
        error!("No se pudo lanzar el comando para abrir carpeta: {}", err);
        "Fallo interno al intentar abrir la carpeta.".to_string()
    })?;

    Ok(())
}

#[tauri::command]
async fn delete_file(state: State<'_, AppState>, path: String) -> Result<(), String> {
    use limpiador_core::{
        types::{FileFlags, FileMetadata, FilePermissions, FileType, Timestamp},
        FileEntry, FileId, FilePath, FileSize,
    };
    use std::time::SystemTime;

    if path.trim().is_empty() {
        return Err("Ruta de archivo vacía".to_string());
    }

    let file_path = PathBuf::from(path.trim());
    let metadata = tokio::fs::metadata(&file_path)
        .await
        .map_err(|err| format!("No se pudo leer el archivo: {}", err))?;

    let settings = state.settings.read().await.clone();
    let manager = create_quarantine_manager(&settings, None);

    let file_entry = FileEntry {
        id: FileId(0),
        path: FilePath::new(file_path.clone()),
        metadata: FileMetadata {
            size: FileSize(metadata.len()),
            modified_time: Timestamp(
                metadata
                    .modified()
                    .unwrap_or(SystemTime::UNIX_EPOCH)
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs() as i64,
            ),
            accessed_time: None,
            created_time: None,
            file_type: if metadata.is_dir() {
                FileType::Directory
            } else {
                FileType::Regular
            },
            permissions: FilePermissions {
                readonly: metadata.permissions().readonly(),
                hidden: false,
                system: false,
            },
        },
        hash_partial: None,
        hash_full: None,
        perceptual_hash: None,
        flags: FileFlags::default(),
    };

    manager
        .quarantine(
            &file_entry,
            "Eliminado individualmente desde la UI".to_string(),
        )
        .await
        .map_err(|err| err.to_string())?;

    Ok(())
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<SettingsPayload, String> {
    let settings = state.settings.read().await;
    Ok(SettingsPayload::from(&*settings))
}

#[tauri::command]
async fn update_settings(
    state: State<'_, AppState>,
    request: UpdateSettingsRequest,
) -> Result<SettingsPayload, String> {
    let mut settings = state.settings.write().await;

    if let Some(value) = request.duplicate_min_size_mb {
        settings.duplicate_min_size_mb = value.max(1);
    }
    if let Some(value) = request.auto_quarantine {
        settings.auto_quarantine = value;
    }
    if let Some(value) = request.verify_before_restore {
        settings.verify_before_restore = value;
    }
    if let Some(value) = request.quarantine_dir {
        settings.quarantine_dir = value;
    }
    if let Some(value) = request.auto_purge_days {
        settings.auto_purge_days = value.max(1);
    }

    if let Err(err) = fs::create_dir_all(&settings.quarantine_dir) {
        return Err(format!(
            "No se pudo preparar el directorio de cuarentena: {}",
            err
        ));
    }

    Ok(SettingsPayload::from(&*settings))
}

#[tauri::command]
async fn find_similar_documents(
    state: State<'_, AppState>,
    request: SimilarDocumentsRequest,
) -> Result<SimilarityAnalysisResponse, String> {
    let path = PathBuf::from(&request.path);
    state.cancel_flag.store(false, Ordering::Relaxed);
    ensure_snapshot(&state, &path).await?;

    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;
    let files = snapshot.files.clone();
    let total_files = files.len();
    drop(snapshot_guard);

    let threshold = request.threshold.unwrap_or(0.70);

    // Contar archivos de documentos soportados
    let supported_extensions = limpiador_similar::DocumentSimilarityFinder::supported_extensions();
    let document_files = files.iter()
        .filter(|f| {
            f.path.as_path()
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| supported_extensions.contains(&ext.to_ascii_lowercase().as_str()))
                .unwrap_or(false)
        })
        .count();

    let files_for_task = files;
    let groups = run_similarity_task(
        move || async move {
            DocumentSimilarityFinder::default()
                .find_similar(files_for_task, threshold)
                .await
        },
        "documentos",
    )
    .await?;

    if state.cancel_flag.load(Ordering::Relaxed) {
        return Err("Operación cancelada por el usuario".to_string());
    }

    let summaries: Vec<GroupSummary> = groups
        .iter()
        .map(|group| GroupSummary::from_duplicate_group(group, "documents"))
        .collect();

    let processed_files: usize = groups.iter().map(|g| g.files.len()).sum();
    let stats = SimilarityStats {
        files_scanned: total_files,
        files_processed: document_files,
        files_skipped: total_files.saturating_sub(document_files),
        groups_found: groups.len(),
        threshold_used: threshold,
    };

    {
        let mut guard = state.document_groups.write().await;
        *guard = groups;
    }

    Ok(SimilarityAnalysisResponse {
        groups: summaries,
        stats,
    })
}

#[tauri::command]
async fn find_similar_images(
    state: State<'_, AppState>,
    request: SimilarImagesRequest,
) -> Result<SimilarityAnalysisResponse, String> {
    let path = PathBuf::from(&request.path);
    state.cancel_flag.store(false, Ordering::Relaxed);
    ensure_snapshot(&state, &path).await?;

    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;
    let files = snapshot.files.clone();
    let total_files = files.len();
    drop(snapshot_guard);

    let threshold = request.threshold.unwrap_or(0.75);

    // Contar archivos de imagen soportados
    const IMAGE_EXTENSIONS: &[&str] = &[
        "jpg", "jpeg", "png", "gif", "bmp", "webp", "tiff", "tif", "avif", "heic",
        "ico", "svg", "psd", "raw", "cr2", "nef", "arw", "dng", "orf", "rw2",
        "jxl", "jp2", "jpx", "j2k",
    ];
    let image_files = files.iter()
        .filter(|f| {
            f.path.as_path()
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| IMAGE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
                .unwrap_or(false)
        })
        .count();

    let files_for_task = files;
    let groups = run_similarity_task(
        move || async move {
            ImageSimilarityFinder::new()
                .find_similar(files_for_task, threshold)
                .await
        },
        "imágenes",
    )
    .await?;

    if state.cancel_flag.load(Ordering::Relaxed) {
        return Err("Operaci7n cancelada por el usuario".to_string());
    }

    let summaries: Vec<GroupSummary> = groups
        .iter()
        .map(|group| GroupSummary::from_duplicate_group(group, "images"))
        .collect();

    let stats = SimilarityStats {
        files_scanned: total_files,
        files_processed: image_files,
        files_skipped: total_files.saturating_sub(image_files),
        groups_found: groups.len(),
        threshold_used: threshold,
    };

    {
        let mut guard = state.image_groups.write().await;
        *guard = groups;
    }

    Ok(SimilarityAnalysisResponse {
        groups: summaries,
        stats,
    })
}

#[tauri::command]
async fn find_similar_audio(
    state: State<'_, AppState>,
    request: SimilarAudioRequest,
) -> Result<Vec<GroupSummary>, String> {
    let path = PathBuf::from(&request.path);
    state.cancel_flag.store(false, Ordering::Relaxed);
    ensure_snapshot(&state, &path).await?;

    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;
    let files = snapshot.files.clone();
    drop(snapshot_guard);

    let mut config = AudioSimilarityConfig::default();
    if let Some(threshold) = request.threshold {
        config.metadata_threshold = threshold.clamp(0.0, 1.0) as f64;
    }

    let groups = run_similarity_task(
        move || async move {
            AudioSimilarityFinder::new(config)
                .find_similar_audio(files)
                .await
        },
        "audio",
    )
    .await?;

    if state.cancel_flag.load(Ordering::Relaxed) {
        return Err("Operación cancelada por el usuario".to_string());
    }

    let summaries: Vec<GroupSummary> = groups
        .iter()
        .map(|group| GroupSummary::from_duplicate_group(group, "audio"))
        .collect();

    {
        let mut guard = state.audio_groups.write().await;
        *guard = groups;
    }

    Ok(summaries)
}

#[tauri::command]
async fn get_stats(state: State<'_, AppState>) -> Result<Stats, String> {
    let snapshot_guard = state.snapshot.read().await;
    let duplicate_guard = state.duplicate_groups.read().await;
    let document_guard = state.document_groups.read().await;
    let image_guard = state.image_groups.read().await;
    let audio_guard = state.audio_groups.read().await;
    let settings = state.settings.read().await.clone();

    let (total_files, total_size, path, scanned_at) =
        if let Some(snapshot) = snapshot_guard.as_ref() {
            (
                snapshot.files.len() as u64,
                snapshot.total_size,
                Some(snapshot.root.display().to_string()),
                Some(snapshot.scanned_at),
            )
        } else {
            (0, 0, None, None)
        };

    let duplicate_files = duplicate_guard
        .iter()
        .map(|group| group.files.len().saturating_sub(1) as u64)
        .sum::<u64>();

    let potential_savings = duplicate_guard
        .iter()
        .map(|group| group.potential_savings.0)
        .sum::<u64>()
        + document_guard
            .iter()
            .map(|group| group.potential_savings.0)
            .sum::<u64>()
        + image_guard
            .iter()
            .map(|group| group.potential_savings.0)
            .sum::<u64>()
        + audio_guard
            .iter()
            .map(|group| group.potential_savings.0)
            .sum::<u64>();

    let quarantine_entries = match create_quarantine_manager(&settings, None).list_all() {
        Ok(entries) => entries.len(),
        Err(err) => {
            warn!("No se pudieron leer entradas de cuarentena: {err}");
            0
        }
    };

    Ok(Stats {
        total_files,
        total_size_bytes: total_size,
        total_size_human: to_human(total_size),
        duplicate_groups: duplicate_guard.len(),
        duplicate_files,
        potential_savings_bytes: potential_savings,
        potential_savings_human: to_human(potential_savings),
        document_groups: document_guard.len(),
        image_groups: image_guard.len(),
        audio_groups: audio_guard.len(),
        quarantine_entries,
        default_duplicate_min_size_mb: settings.duplicate_min_size_mb,
        auto_quarantine_enabled: settings.auto_quarantine,
        last_scanned_path: path,
        last_scanned_at: scanned_at.map(|ts| ts.to_rfc3339()),
    })
}

#[derive(Debug, Serialize)]
struct CleanCategoryInfo {
    id: String,
    name: String,
    description: String,
    enabled: bool,
}

#[derive(Debug, Deserialize)]
struct PreviewCleaningRequest {
    categories: Vec<String>,
    min_age_days: Option<u32>,
    limit: Option<usize>,
}

#[derive(Debug, Serialize)]
struct CleanableFileSummary {
    path: String,
    size_bytes: u64,
    size_human: String,
    category: String,
    reason: String,
    age_days: u32,
}

#[derive(Debug, Deserialize)]
struct ExecuteCleaningRequest {
    categories: Vec<String>,
    min_age_days: Option<u32>,
    limit: Option<usize>,
    dry_run: bool,
}

#[derive(Debug, Serialize)]
struct CleaningReport {
    files_processed: usize,
    files_deleted: usize,
    space_freed_bytes: u64,
    space_freed_human: String,
    errors: Vec<String>,
    duration_ms: u64,
}

#[derive(Debug, Deserialize)]
struct ApplyRulesRequest {
    rules_file: String,
    target_path: String,
    dry_run: bool,
}

#[derive(Debug, Serialize)]
struct RuleExecutionSummary {
    total_files_processed: usize,
    total_rules_matched: usize,
    total_actions_executed: usize,
    results: Vec<RuleResultSummary>,
}

#[derive(Debug, Serialize)]
struct RuleResultSummary {
    file_path: String,
    rule_name: String,
    actions_executed: Vec<String>,
    success: bool,
    error: Option<String>,
}

#[tauri::command]
async fn list_clean_categories() -> Result<Vec<CleanCategoryInfo>, String> {
    Ok(vec![
        CleanCategoryInfo {
            id: "browser_cache".to_string(),
            name: "Browser Cache".to_string(),
            description: "Temporary cache from Chrome, Firefox, Edge, Safari, and Brave"
                .to_string(),
            enabled: true,
        },
        CleanCategoryInfo {
            id: "temp_files".to_string(),
            name: "Temporary Files".to_string(),
            description: "System and application temporary files".to_string(),
            enabled: true,
        },
        CleanCategoryInfo {
            id: "thumbnails".to_string(),
            name: "Thumbnail Cache".to_string(),
            description: "Windows, macOS, and Linux thumbnail caches".to_string(),
            enabled: true,
        },
        CleanCategoryInfo {
            id: "old_logs".to_string(),
            name: "Old Log Files".to_string(),
            description: "Application and system log files older than threshold".to_string(),
            enabled: true,
        },
        CleanCategoryInfo {
            id: "uninstall_leftovers".to_string(),
            name: "Uninstall Leftovers".to_string(),
            description: "Residual files from uninstalled applications".to_string(),
            enabled: true,
        },
        CleanCategoryInfo {
            id: "old_downloads".to_string(),
            name: "Old Downloads".to_string(),
            description: "Unused files in Downloads folder older than threshold".to_string(),
            enabled: true,
        },
    ])
}

#[tauri::command]
async fn preview_cleaning(
    state: State<'_, AppState>,
    request: PreviewCleaningRequest,
) -> Result<Vec<CleanableFileSummary>, String> {
    let categories: Vec<CleanCategory> = request
        .categories
        .iter()
        .filter_map(|cat| match cat.as_str() {
            "browser_cache" => Some(CleanCategory::BrowserCache),
            "temp_files" => Some(CleanCategory::TempFiles),
            "thumbnails" => Some(CleanCategory::Thumbnails),
            "old_logs" => Some(CleanCategory::OldLogs),
            "uninstall_leftovers" => Some(CleanCategory::UninstallLeftovers),
            "downloads" => Some(CleanCategory::Downloads),
            _ => None,
        })
        .collect();

    if categories.is_empty() {
        return Err("Must select at least one category".to_string());
    }

    let engine = CleanerEngine::new();
    let options = CleanOptions {
        categories,
        min_age_days: request.min_age_days.unwrap_or(30),
        limit: request.limit,
        dry_run: true,
        use_quarantine: false,
        protected_dirs: Vec::new(),
        strict_protection: true,
        parallel: true,
    };

    let cleanable = engine
        .find_cleanable(&options)
        .await
        .map_err(|err| err.to_string())?;

    let summaries: Vec<CleanableFileSummary> = cleanable
        .iter()
        .map(|file| {
            let age_days = file.age_days();
            let reason = file.reason.explain();

            CleanableFileSummary {
                path: file.path.display().to_string(),
                size_bytes: file.size,
                size_human: to_human(file.size),
                category: file.category.name().to_string(),
                reason,
                age_days,
            }
        })
        .collect();

    {
        let mut guard = state.clean_preview.write().await;
        *guard = cleanable;
    }

    Ok(summaries)
}

#[tauri::command]
async fn execute_cleaning(
    state: State<'_, AppState>,
    request: ExecuteCleaningRequest,
) -> Result<CleaningReport, String> {
    let categories: Vec<CleanCategory> = request
        .categories
        .iter()
        .filter_map(|cat| match cat.as_str() {
            "browser_cache" => Some(CleanCategory::BrowserCache),
            "temp_files" => Some(CleanCategory::TempFiles),
            "thumbnails" => Some(CleanCategory::Thumbnails),
            "old_logs" => Some(CleanCategory::OldLogs),
            "uninstall_leftovers" => Some(CleanCategory::UninstallLeftovers),
            "downloads" => Some(CleanCategory::Downloads),
            _ => None,
        })
        .collect();

    if categories.is_empty() {
        return Err("Must select at least one category".to_string());
    }

    let engine = CleanerEngine::new();
    let options = CleanOptions {
        categories,
        min_age_days: request.min_age_days.unwrap_or(30),
        limit: request.limit,
        dry_run: request.dry_run,
        use_quarantine: false,
        protected_dirs: Vec::new(),
        strict_protection: true,
        parallel: true,
    };

    let cleanable = engine
        .find_cleanable(&options)
        .await
        .map_err(|err| err.to_string())?;

    let report = engine
        .clean(cleanable, &options)
        .await
        .map_err(|err| err.to_string())?;

    {
        let mut guard = state.clean_preview.write().await;
        guard.clear();
    }

    let duration_ms = report.duration.as_millis() as u64;
    let errors = report
        .failed_files
        .iter()
        .map(|failed| format!("{}: {}", failed.path.display(), failed.reason))
        .collect();

    Ok(CleaningReport {
        files_processed: report.stats.files_found,
        files_deleted: report.stats.files_cleaned,
        space_freed_bytes: report.stats.space_freed,
        space_freed_human: to_human(report.stats.space_freed),
        errors,
        duration_ms,
    })
}

#[tauri::command]
async fn apply_rules(
    state: State<'_, AppState>,
    request: ApplyRulesRequest,
) -> Result<RuleExecutionSummary, String> {
    let rules_path = PathBuf::from(&request.rules_file);
    if !rules_path.exists() {
        return Err(format!("Rules file not found: {}", request.rules_file));
    }

    let rules_content = fs::read_to_string(&rules_path)
        .map_err(|err| format!("Failed to read rules file: {}", err))?;

    let mut engine = RuleEngine::new();

    if rules_path.extension().and_then(|e| e.to_str()) == Some("json") {
        engine
            .load_from_json(&rules_content)
            .map_err(|err| err.to_string())?;
    } else {
        engine
            .load_from_yaml(&rules_content)
            .map_err(|err| err.to_string())?;
    }

    for rule in engine.rules() {
        engine
            .validate_rule(rule)
            .map_err(|err| format!("Invalid rule '{}': {}", rule.name, err))?;
    }

    let target_path = PathBuf::from(&request.target_path);
    ensure_snapshot(&state, &target_path).await?;

    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Must scan directory first".to_string())?;
    let files = snapshot.files.clone();
    drop(snapshot_guard);

    let report = engine
        .apply_rules(&files, request.dry_run)
        .await
        .map_err(|err| err.to_string())?;

    let results: Vec<RuleResultSummary> = report
        .results
        .iter()
        .map(|result| RuleResultSummary {
            file_path: result.file_path.display().to_string(),
            rule_name: result.rule_name.clone(),
            actions_executed: result.actions_executed.clone(),
            success: result.success,
            error: result.error.clone(),
        })
        .collect();

    Ok(RuleExecutionSummary {
        total_files_processed: report.total_files_processed,
        total_rules_matched: report.total_rules_matched,
        total_actions_executed: report.total_actions_executed,
        results,
    })
}

#[tauri::command]
async fn analyze_compression_candidates(
    state: State<'_, AppState>,
    request: CompressionAnalysisRequest,
) -> Result<Value, String> {
    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;

    let config = CompressionAnalyzerConfig {
        min_file_size: request.min_file_size.unwrap_or(1_048_576),
        min_days_old: request.min_days_old.unwrap_or(90),
        min_savings_ratio: request.min_savings_ratio.unwrap_or(0.2),
    };

    let analyzer = CompressionAnalyzer::new(config);
    let report = analyzer
        .analyze_files(&snapshot.files)
        .map_err(|err| err.to_string())?;

    serde_json::to_value(report).map_err(|err| err.to_string())
}

#[tauri::command]
async fn compress_file(
    _state: State<'_, AppState>,
    request: CompressFileRequest,
) -> Result<Value, String> {
    let file_path = PathBuf::from(&request.file_path);
    if !file_path.exists() {
        return Err("El archivo no existe".to_string());
    }

    let format = match request.format.to_lowercase().as_str() {
        "zstd" => CompressionFormat::Zstd,
        "lz4" => CompressionFormat::Lz4,
        "brotli" => CompressionFormat::Brotli,
        "lzma" | "lzma2" => CompressionFormat::Lzma2,
        other => return Err(format!("Formato de compresion desconocido: {}", other)),
    };

    let remove_original = !request.preserve_original.unwrap_or(false);

    let compression_result = async_runtime::spawn_blocking(move || {
        use std::fs;

        let (format_ext, format_variant) = match format {
            CompressionFormat::Zstd => ("zst", CompressionFormat::Zstd),
            CompressionFormat::Lz4 => ("lz4", CompressionFormat::Lz4),
            CompressionFormat::Brotli => ("br", CompressionFormat::Brotli),
            CompressionFormat::Lzma2 => ("xz", CompressionFormat::Lzma2),
        };

        let compressed_path = match file_path.extension().and_then(|s| s.to_str()) {
            Some(ext) if !ext.is_empty() => {
                file_path.with_extension(format!("{}.{}", ext, format_ext))
            }
            _ => file_path.with_extension(format_ext),
        };

        let compressor = create_compressor(format_variant, 3);
        let result = compressor.compress(&file_path, &compressed_path)?;

        if remove_original {
            fs::remove_file(&file_path)?;
        }

        Ok::<_, CoreError>((compressed_path, result))
    })
    .await
    .map_err(|err| {
        error!("Tarea de compresion fallo: {}", err);
        "No se pudo completar la compresion solicitada.".to_string()
    })?
    .map_err(|err| err.to_string())?;

    let (compressed_path, result) = compression_result;
    let savings_ratio = if result.original_size == 0 {
        0.0
    } else {
        1.0 - (result.compressed_size as f64 / result.original_size as f64)
    };

    Ok(json!({
        "success": true,
        "original_path": request.file_path,
        "compressed_path": compressed_path.display().to_string(),
        "original_size": result.original_size,
        "compressed_size": result.compressed_size,
        "savings_bytes": result.original_size.saturating_sub(result.compressed_size),
        "savings_ratio": savings_ratio,
        "format": request.format.to_lowercase(),
        "preserved_original": !remove_original,
    }))
}

#[tauri::command]
async fn list_snapshot_files(
    state: State<'_, AppState>,
    filter: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<String>, String> {
    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;

    let limit = limit.unwrap_or(100).max(1);
    let filters = if let Some(filter) = filter.as_ref().map(|f| f.trim()).filter(|f| !f.is_empty())
    {
        compile_wildcard_filters(filter)?
    } else {
        Vec::new()
    };

    let mut results = Vec::new();
    for entry in &snapshot.files {
        let path_str = entry.path.as_path().display().to_string();
        if filters.is_empty() {
            results.push(path_str);
        } else {
            let normalized = path_str.replace('\\', "/");
            if filters.iter().any(|regex| regex.is_match(&normalized)) {
                results.push(path_str);
            }
        }

        if results.len() >= limit {
            break;
        }
    }

    Ok(results)
}

#[tauri::command]
async fn execute_batch_operation(
    state: State<'_, AppState>,
    operation: BatchOperation,
    file_ids: Vec<String>,
    dry_run: bool,
) -> Result<Value, String> {
    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;

    let id_set: HashSet<String> = file_ids.into_iter().collect();
    let files: Vec<FileEntry> = snapshot
        .files
        .iter()
        .filter(|entry| id_set.contains(&entry.path.as_path().display().to_string()))
        .cloned()
        .collect();

    if files.is_empty() {
        return Err(
            "No se encontraron archivos coincidentes para la operacion solicitada.".to_string(),
        );
    }

    let processor = BatchProcessor::new(dry_run);
    let result = processor
        .execute(files, operation)
        .await
        .map_err(|err| err.to_string())?;

    serde_json::to_value(&result).map_err(|err| err.to_string())
}

#[tauri::command]
async fn get_analytics(state: State<'_, AppState>) -> Result<Value, String> {
    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;

    let engine = AnalyticsEngine::new();
    let report = engine
        .generate_report(&snapshot.files)
        .map_err(|err| err.to_string())?;

    serde_json::to_value(&report).map_err(|err| err.to_string())
}

#[tauri::command]
async fn advanced_search(
    state: State<'_, AppState>,
    filter: AdvancedSearchFilter,
) -> Result<Vec<FileSummary>, String> {
    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;

    let searcher = AdvancedSearcher::new();
    let results = searcher
        .search(&snapshot.files, &filter)
        .map_err(|err| err.to_string())?;

    Ok(results.iter().map(FileSummary::from_entry).collect())
}

#[tauri::command]
async fn analyze_file_usage(
    state: State<'_, AppState>,
    request: UsageAnalysisRequest,
) -> Result<Value, String> {
    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;

    let config = UsageAnalyzerConfig {
        unused_days_threshold: request.unused_days_threshold.unwrap_or(180),
        min_size_for_archival: request.min_size_for_archival.unwrap_or(10 * 1024 * 1024),
        top_results_limit: request.top_results_limit.unwrap_or(100),
    };

    let analyzer = UsageAnalyzer::new(config);
    let report = analyzer
        .generate_report(&snapshot.files)
        .map_err(|err| err.to_string())?;

    serde_json::to_value(&report).map_err(|err| err.to_string())
}

#[tauri::command]
fn get_system_info() -> SystemInfo {
    SystemInfo {
        os: std::env::consts::OS.to_string(),
        version: "1.0.0".to_string(),
        hostname: hostname::get()
            .map(|h| h.to_string_lossy().to_string())
            .unwrap_or_else(|_| "Unknown".to_string()),
    }
}

#[tauri::command]
fn cancel_tasks(state: State<'_, AppState>) -> Result<(), String> {
    state.cancel_flag.store(true, Ordering::Relaxed);
    Ok(())
}

// ============================================================================
// Dev Mode Commands
// ============================================================================

#[tauri::command]
async fn get_dev_languages() -> Result<Vec<DevLanguage>, String> {
    Ok(get_dev_language_patterns())
}

#[tauri::command]
async fn find_dev_artifacts(
    state: State<'_, AppState>,
    request: DevArtifactRequest,
) -> Result<DevArtifactResponse, String> {
    // Require existing snapshot
    let snapshot_guard = state.snapshot.read().await;
    let snapshot = snapshot_guard
        .as_ref()
        .ok_or_else(|| "Debes realizar un escaneo primero".to_string())?;

    if request.languages.is_empty() {
        return Err("Debes seleccionar al menos un lenguaje".to_string());
    }

    // Get patterns for selected languages
    let all_languages = get_dev_language_patterns();
    let selected_languages: Vec<&DevLanguage> = all_languages
        .iter()
        .filter(|lang| request.languages.contains(&lang.id))
        .collect();

    if selected_languages.is_empty() {
        return Err("No se encontraron patrones para los lenguajes seleccionados".to_string());
    }

    // Build a list of (pattern, language_name) tuples
    let mut pattern_lang_map: Vec<(String, String)> = Vec::new();
    for lang in &selected_languages {
        for pattern in &lang.patterns {
            pattern_lang_map.push((pattern.clone(), lang.name.clone()));
        }
    }

    // Find directories matching the patterns
    // We need to find directories by name matching the patterns
    use limpiador_core::types::FileType;

    let mut matched_dirs: HashMap<PathBuf, (String, String)> = HashMap::new();

    for entry in &snapshot.files {
        // Only check directories
        if !matches!(entry.metadata.file_type, FileType::Directory) {
            continue;
        }

        let path = entry.path.as_path();
        // Normalize path for cross-platform matching
        let path_str = path.display().to_string().replace('\\', "/");

        // Get the directory name
        if let Some(dir_name) = path.file_name().and_then(|n| n.to_str()) {
            // Check if this directory name matches any pattern
            for (pattern, lang_name) in &pattern_lang_map {
                // Handle glob patterns like *.egg-info
                let is_match = if pattern.contains('*') {
                    // Simple glob matching for patterns like *.egg-info
                    let pattern_without_star = pattern.trim_start_matches('*');
                    dir_name.ends_with(pattern_without_star)
                } else {
                    dir_name == pattern
                };

                if is_match {
                    // Check if this dir is not already under another matched dir
                    let is_nested = matched_dirs.keys().any(|existing| {
                        let existing_str = existing.display().to_string().replace('\\', "/");
                        path_str.starts_with(&existing_str) && path_str != existing_str
                    });

                    if !is_nested {
                        // Also remove any already-matched dirs that would be children of this one
                        matched_dirs.retain(|existing, _| {
                            let existing_str = existing.display().to_string().replace('\\', "/");
                            !existing_str.starts_with(&path_str) || existing_str == path_str
                        });

                        matched_dirs
                            .insert(path.to_path_buf(), (pattern.clone(), lang_name.clone()));
                    }
                    break;
                }
            }
        }
    }

    // For each matched directory, compute aggregate size and file count
    let mut artifacts: Vec<DevArtifact> = Vec::new();

    for (dir_path, (pattern, lang_name)) in &matched_dirs {
        let dir_path_str = dir_path.display().to_string().replace('\\', "/");
        let mut total_size: u64 = 0;
        let mut file_count: usize = 0;
        let mut most_recent_modified: Option<i64> = None;

        for entry in &snapshot.files {
            let entry_path_str = entry
                .path
                .as_path()
                .display()
                .to_string()
                .replace('\\', "/");

            // Check if this entry is inside the matched directory
            if entry_path_str.starts_with(&dir_path_str) {
                total_size += entry.metadata.size.0;
                file_count += 1;

                // Track most recent modification
                let modified = entry.metadata.modified_time.0;
                if most_recent_modified.map_or(true, |m| modified > m) {
                    most_recent_modified = Some(modified);
                }
            }
        }

        // Convert most recent modified to datetime string
        let last_modified = most_recent_modified.and_then(|ts| {
            limpiador_core::types::Timestamp(ts)
                .to_datetime()
                .map(|dt| dt.to_rfc3339())
        });

        artifacts.push(DevArtifact {
            path: dir_path.display().to_string(),
            size_bytes: total_size,
            size_human: to_human(total_size),
            file_count,
            language: lang_name.clone(),
            pattern_matched: pattern.clone(),
            last_modified,
        });
    }

    // Sort by size descending
    artifacts.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    let total_size: u64 = artifacts.iter().map(|a| a.size_bytes).sum();
    let total_count = artifacts.len();

    Ok(DevArtifactResponse {
        artifacts,
        total_size_bytes: total_size,
        total_size_human: to_human(total_size),
        total_count,
    })
}

#[tauri::command]
async fn delete_dev_artifact(
    _state: State<'_, AppState>,
    request: DeleteDevArtifactRequest,
) -> Result<DeleteDevArtifactResponse, String> {
    let path = PathBuf::from(&request.path);

    if !path.exists() {
        return Err("El directorio no existe".to_string());
    }

    if !path.is_dir() {
        return Err("La ruta especificada no es un directorio".to_string());
    }

    // Safety check: make sure we're not deleting something critical
    let path_str = path.display().to_string().replace('\\', "/").to_lowercase();

    // Prevent deleting system directories
    let forbidden_patterns = [
        "/usr",
        "/bin",
        "/sbin",
        "/etc",
        "/var",
        "/home",
        "/root",
        "c:/windows",
        "c:/program files",
        "c:/users",
    ];

    for forbidden in &forbidden_patterns {
        if path_str == *forbidden
            || path_str.starts_with(&format!("{}/", forbidden))
                && path_str.matches('/').count() <= 2
        {
            return Err("No se puede eliminar directorios del sistema".to_string());
        }
    }

    if request.dry_run {
        // Calculate what would be deleted
        let mut total_size: u64 = 0;
        let mut file_count: usize = 0;

        for entry in walkdir::WalkDir::new(&path)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            if entry.file_type().is_file() {
                if let Ok(meta) = entry.metadata() {
                    total_size += meta.len();
                    file_count += 1;
                }
            }
        }

        return Ok(DeleteDevArtifactResponse {
            success: true,
            deleted_size_bytes: total_size,
            deleted_size_human: to_human(total_size),
            deleted_files: file_count,
            message: format!(
                "Modo prueba: se eliminarian {} archivos ({}) de {}",
                file_count,
                to_human(total_size),
                path.display()
            ),
        });
    }

    // Actually delete the directory
    let mut total_size: u64 = 0;
    let mut file_count: usize = 0;

    // First, calculate size before deletion
    for entry in walkdir::WalkDir::new(&path)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        if entry.file_type().is_file() {
            if let Ok(meta) = entry.metadata() {
                total_size += meta.len();
                file_count += 1;
            }
        }
    }

    // Now delete recursively
    match fs::remove_dir_all(&path) {
        Ok(_) => Ok(DeleteDevArtifactResponse {
            success: true,
            deleted_size_bytes: total_size,
            deleted_size_human: to_human(total_size),
            deleted_files: file_count,
            message: format!(
                "Eliminado exitosamente: {} archivos ({}) de {}",
                file_count,
                to_human(total_size),
                path.display()
            ),
        }),
        Err(e) => Err(format!("Error al eliminar {}: {}", path.display(), e)),
    }
}

fn main() {
    if let Err(err) = tracing_subscriber::fmt().with_env_filter("info").try_init() {
        eprintln!("No se pudo inicializar tracing: {err}");
    }

    tauri::Builder::default()
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            scan_directory,
            find_duplicates,
            list_duplicate_groups,
            resolve_duplicate_group,
            list_clean_categories,
            preview_cleaning,
            execute_cleaning,
            find_similar_documents,
            find_similar_images,
            find_similar_audio,
            apply_rules,
            list_quarantine_entries,
            restore_quarantine_entry,
            purge_quarantine,
            delete_file,
            open_file_location,
            get_settings,
            update_settings,
            get_stats,
            get_system_info,
            cancel_tasks,
            analyze_compression_candidates,
            compress_file,
            list_snapshot_files,
            execute_batch_operation,
            get_analytics,
            advanced_search,
            analyze_file_usage,
            get_dev_languages,
            find_dev_artifacts,
            delete_dev_artifact,
        ])
        .setup(|_app| Ok(()))
        .run(tauri::generate_context!())
        .unwrap_or_else(|err| error!("Error al ejecutar la aplicación Tauri: {err}"));
}
