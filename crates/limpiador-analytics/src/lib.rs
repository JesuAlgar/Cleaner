/*!
# Analytics and Advanced Search

Provides visual analytics (disk usage, file distribution, timeline) and advanced search capabilities
(by extension, date, size, MIME type, regex) for Limpiador.
*/

use chrono::{DateTime, Datelike, Utc};
use limpiador_core::{FileEntry, FileSize, Result as CoreResult};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tracing::{debug, info};

pub mod search;
pub use search::{AdvancedSearchFilter, AdvancedSearcher};

/// Statistics about file types in a scan
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileTypeDistribution {
    pub extension: String,
    pub count: usize,
    pub total_size: u64,
    pub total_size_human: String,
    pub percentage: f64,
}

/// Disk usage statistics by directory
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryUsage {
    pub path: String,
    pub size: u64,
    pub size_human: String,
    pub file_count: usize,
    pub percentage: f64,
}

/// Timeline data showing file creation/modification over time
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimelineBucket {
    pub year: i32,
    pub month: u32,
    pub count: usize,
    pub total_size: u64,
    pub total_size_human: String,
}

/// Complete analytics report
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AnalyticsReport {
    pub file_type_distribution: Vec<FileTypeDistribution>,
    pub directory_usage: Vec<DirectoryUsage>,
    pub timeline: Vec<TimelineBucket>,
    pub total_files: usize,
    pub total_size: u64,
    pub total_size_human: String,
}

/// Analytics engine for generating visual statistics
pub struct AnalyticsEngine;

impl AnalyticsEngine {
    pub fn new() -> Self {
        Self
    }

    /// Generate complete analytics report from files
    pub fn generate_report(&self, files: &[FileEntry]) -> CoreResult<AnalyticsReport> {
        info!("Generating analytics report for {} files", files.len());

        let total_files = files.len();
        let total_size: u64 = files.iter().map(|f| f.metadata.size.0).sum();

        let file_type_distribution = self.analyze_file_types(files, total_size);
        let directory_usage = self.analyze_directory_usage(files, total_size);
        let timeline = self.analyze_timeline(files);

        Ok(AnalyticsReport {
            file_type_distribution,
            directory_usage,
            timeline,
            total_files,
            total_size,
            total_size_human: format_size(total_size),
        })
    }

    /// Analyze file type distribution
    fn analyze_file_types(
        &self,
        files: &[FileEntry],
        total_size: u64,
    ) -> Vec<FileTypeDistribution> {
        debug!("Analyzing file type distribution");

        let mut type_stats: HashMap<String, (usize, u64)> = HashMap::new();

        for file in files {
            let ext = file
                .path
                .as_path()
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("(sin extensión)")
                .to_lowercase();

            let entry = type_stats.entry(ext).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += file.metadata.size.0;
        }

        let mut distribution: Vec<FileTypeDistribution> = type_stats
            .into_iter()
            .map(|(ext, (count, size))| FileTypeDistribution {
                extension: ext,
                count,
                total_size: size,
                total_size_human: format_size(size),
                percentage: if total_size > 0 {
                    (size as f64 / total_size as f64) * 100.0
                } else {
                    0.0
                },
            })
            .collect();

        // Sort by size descending
        distribution.sort_by(|a, b| b.total_size.cmp(&a.total_size));

        // Limit to top 20 + "Others"
        if distribution.len() > 20 {
            let others: Vec<_> = distribution.drain(20..).collect();
            let others_count: usize = others.iter().map(|d| d.count).sum();
            let others_size: u64 = others.iter().map(|d| d.total_size).sum();

            distribution.push(FileTypeDistribution {
                extension: "Otros".to_string(),
                count: others_count,
                total_size: others_size,
                total_size_human: format_size(others_size),
                percentage: if total_size > 0 {
                    (others_size as f64 / total_size as f64) * 100.0
                } else {
                    0.0
                },
            });
        }

        distribution
    }

    /// Analyze directory usage
    fn analyze_directory_usage(&self, files: &[FileEntry], total_size: u64) -> Vec<DirectoryUsage> {
        debug!("Analyzing directory usage");

        let mut dir_stats: HashMap<PathBuf, (usize, u64)> = HashMap::new();

        for file in files {
            if let Some(parent) = file.path.as_path().parent() {
                let entry = dir_stats.entry(parent.to_path_buf()).or_insert((0, 0));
                entry.0 += 1;
                entry.1 += file.metadata.size.0;
            }
        }

        let mut usage: Vec<DirectoryUsage> = dir_stats
            .into_iter()
            .map(|(path, (count, size))| DirectoryUsage {
                path: path.display().to_string(),
                size,
                size_human: format_size(size),
                file_count: count,
                percentage: if total_size > 0 {
                    (size as f64 / total_size as f64) * 100.0
                } else {
                    0.0
                },
            })
            .collect();

        // Sort by size descending
        usage.sort_by(|a, b| b.size.cmp(&a.size));

        // Limit to top 50
        usage.truncate(50);

        usage
    }

    /// Analyze timeline (modification dates)
    fn analyze_timeline(&self, files: &[FileEntry]) -> Vec<TimelineBucket> {
        debug!("Analyzing timeline");

        let mut timeline_stats: HashMap<(i32, u32), (usize, u64)> = HashMap::new();

        for file in files {
            if let Some(dt) = file.metadata.modified_time.to_datetime() {
                let key = (dt.year(), dt.month());
                let entry = timeline_stats.entry(key).or_insert((0, 0));
                entry.0 += 1;
                entry.1 += file.metadata.size.0;
            }
        }

        let mut timeline: Vec<TimelineBucket> = timeline_stats
            .into_iter()
            .map(|((year, month), (count, size))| TimelineBucket {
                year,
                month,
                count,
                total_size: size,
                total_size_human: format_size(size),
            })
            .collect();

        // Sort by date ascending
        timeline.sort_by(|a, b| (a.year, a.month).cmp(&(b.year, b.month)));

        timeline
    }
}

impl Default for AnalyticsEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Format file size to human-readable string
fn format_size(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_index = 0;

    while size >= 1024.0 && unit_index < UNITS.len() - 1 {
        size /= 1024.0;
        unit_index += 1;
    }

    if unit_index == 0 {
        format!("{} {}", size as u64, UNITS[unit_index])
    } else {
        format!("{:.2} {}", size, UNITS[unit_index])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_size() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(500), "500 B");
        assert_eq!(format_size(1024), "1.00 KB");
        assert_eq!(format_size(1024 * 1024), "1.00 MB");
        assert_eq!(format_size(1024 * 1024 * 1024), "1.00 GB");
    }
}
