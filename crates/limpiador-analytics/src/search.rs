/*!
# Advanced Search Module

Provides advanced search capabilities with filters by extension, date, size, MIME type, and regex.
*/

use chrono::{DateTime, Utc};
use limpiador_core::{FileEntry, Result as CoreResult};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::Path;
use tracing::{debug, info};

/// MIME type categories
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum MimeCategory {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Code,
    Other,
}

/// Date filter options
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DateFilter {
    After(DateTime<Utc>),
    Before(DateTime<Utc>),
    Between {
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    },
}

/// Size filter options
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeFilter {
    Exactly(u64),
    LessThan(u64),
    GreaterThan(u64),
    Between { min: u64, max: u64 },
}

/// Advanced search filter
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdvancedSearchFilter {
    /// Filter by file extensions (e.g., ["pdf", "docx"])
    pub extensions: Option<Vec<String>>,

    /// Filter by MIME type category
    pub mime_category: Option<MimeCategory>,

    /// Filter by modification date
    pub date_filter: Option<DateFilter>,

    /// Filter by file size
    pub size_filter: Option<SizeFilter>,

    /// Filter by filename regex pattern
    pub name_pattern: Option<String>,

    /// Filter by path regex pattern
    pub path_pattern: Option<String>,
}

impl Default for AdvancedSearchFilter {
    fn default() -> Self {
        Self {
            extensions: None,
            mime_category: None,
            date_filter: None,
            size_filter: None,
            name_pattern: None,
            path_pattern: None,
        }
    }
}

/// Advanced search engine
pub struct AdvancedSearcher;

impl AdvancedSearcher {
    pub fn new() -> Self {
        Self
    }

    /// Search files with advanced filters
    pub fn search(
        &self,
        files: &[FileEntry],
        filter: &AdvancedSearchFilter,
    ) -> CoreResult<Vec<FileEntry>> {
        info!("Performing advanced search on {} files", files.len());

        // Compile regex patterns if provided
        let name_regex =
            if let Some(pattern) = &filter.name_pattern {
                Some(Regex::new(pattern).map_err(|e| {
                    limpiador_core::Error::Other(format!("Invalid name regex: {}", e))
                })?)
            } else {
                None
            };

        let path_regex =
            if let Some(pattern) = &filter.path_pattern {
                Some(Regex::new(pattern).map_err(|e| {
                    limpiador_core::Error::Other(format!("Invalid path regex: {}", e))
                })?)
            } else {
                None
            };

        // Filter files
        let results: Vec<FileEntry> = files
            .iter()
            .filter(|file| {
                // Extension filter
                if let Some(exts) = &filter.extensions {
                    if let Some(ext) = file.path.as_path().extension().and_then(|e| e.to_str()) {
                        if !exts.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
                            return false;
                        }
                    } else {
                        return false;
                    }
                }

                // MIME category filter
                if let Some(category) = &filter.mime_category {
                    if !self.matches_mime_category(file.path.as_path(), category) {
                        return false;
                    }
                }

                // Date filter
                if let Some(date_filter) = &filter.date_filter {
                    if let Some(modified) = file.metadata.modified_time.to_datetime() {
                        match date_filter {
                            DateFilter::After(dt) => {
                                if modified <= *dt {
                                    return false;
                                }
                            }
                            DateFilter::Before(dt) => {
                                if modified >= *dt {
                                    return false;
                                }
                            }
                            DateFilter::Between { start, end } => {
                                if modified < *start || modified > *end {
                                    return false;
                                }
                            }
                        }
                    } else {
                        return false;
                    }
                }

                // Size filter
                if let Some(size_filter) = &filter.size_filter {
                    let size = file.metadata.size.0;
                    match size_filter {
                        SizeFilter::Exactly(s) => {
                            if size != *s {
                                return false;
                            }
                        }
                        SizeFilter::LessThan(s) => {
                            if size >= *s {
                                return false;
                            }
                        }
                        SizeFilter::GreaterThan(s) => {
                            if size <= *s {
                                return false;
                            }
                        }
                        SizeFilter::Between { min, max } => {
                            if size < *min || size > *max {
                                return false;
                            }
                        }
                    }
                }

                // Name regex filter
                if let Some(regex) = &name_regex {
                    if let Some(name) = file.path.as_path().file_name().and_then(|n| n.to_str()) {
                        if !regex.is_match(name) {
                            return false;
                        }
                    } else {
                        return false;
                    }
                }

                // Path regex filter
                if let Some(regex) = &path_regex {
                    if !regex.is_match(&file.path.as_path().display().to_string()) {
                        return false;
                    }
                }

                true
            })
            .cloned()
            .collect();

        info!("Advanced search found {} matching files", results.len());
        Ok(results)
    }

    /// Check if file matches MIME category
    fn matches_mime_category(&self, path: &Path, category: &MimeCategory) -> bool {
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            let ext = ext.to_lowercase();
            match category {
                MimeCategory::Image => {
                    matches!(
                        ext.as_str(),
                        "jpg"
                            | "jpeg"
                            | "png"
                            | "gif"
                            | "bmp"
                            | "webp"
                            | "svg"
                            | "ico"
                            | "tiff"
                            | "tif"
                    )
                }
                MimeCategory::Video => {
                    matches!(
                        ext.as_str(),
                        "mp4"
                            | "mkv"
                            | "avi"
                            | "mov"
                            | "wmv"
                            | "flv"
                            | "webm"
                            | "m4v"
                            | "mpg"
                            | "mpeg"
                            | "3gp"
                            | "ogv"
                    )
                }
                MimeCategory::Audio => {
                    matches!(
                        ext.as_str(),
                        "mp3"
                            | "flac"
                            | "wav"
                            | "ogg"
                            | "m4a"
                            | "aac"
                            | "wma"
                            | "opus"
                            | "ape"
                            | "wv"
                            | "tta"
                    )
                }
                MimeCategory::Document => {
                    matches!(
                        ext.as_str(),
                        "pdf"
                            | "doc"
                            | "docx"
                            | "txt"
                            | "rtf"
                            | "odt"
                            | "xls"
                            | "xlsx"
                            | "ppt"
                            | "pptx"
                            | "ods"
                            | "odp"
                    )
                }
                MimeCategory::Archive => {
                    matches!(
                        ext.as_str(),
                        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "iso"
                    )
                }
                MimeCategory::Code => {
                    matches!(
                        ext.as_str(),
                        "rs" | "py"
                            | "js"
                            | "ts"
                            | "java"
                            | "c"
                            | "cpp"
                            | "h"
                            | "hpp"
                            | "go"
                            | "rb"
                            | "php"
                            | "html"
                            | "css"
                            | "json"
                            | "xml"
                            | "yaml"
                            | "toml"
                    )
                }
                MimeCategory::Other => true,
            }
        } else {
            false
        }
    }
}

impl Default for AdvancedSearcher {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mime_category_matching() {
        let searcher = AdvancedSearcher::new();

        assert!(searcher.matches_mime_category(Path::new("test.jpg"), &MimeCategory::Image));
        assert!(searcher.matches_mime_category(Path::new("test.mp4"), &MimeCategory::Video));
        assert!(searcher.matches_mime_category(Path::new("test.mp3"), &MimeCategory::Audio));
        assert!(searcher.matches_mime_category(Path::new("test.pdf"), &MimeCategory::Document));
        assert!(searcher.matches_mime_category(Path::new("test.zip"), &MimeCategory::Archive));
        assert!(searcher.matches_mime_category(Path::new("test.rs"), &MimeCategory::Code));
    }
}
