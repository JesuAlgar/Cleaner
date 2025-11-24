/*!
# Custom Rules Engine

Sistema de reglas personalizadas para automatización avanzada.

Permite crear reglas del tipo:
- SI (condición) ENTONCES (acción)
- Condiciones: tamaño, fecha, extensión, patrón de nombre, etc.
- Acciones: mover, renombrar, comprimir, eliminar, etiquetar
*/

use super::rename::RenamePattern;
use chrono::{DateTime, Utc};
use limpiador_core::FileEntry;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Condición para una regla
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleCondition {
    /// Tamaño de archivo
    FileSize {
        operator: ComparisonOperator,
        value: u64,
    },

    /// Extensión de archivo
    Extension { extensions: Vec<String> },

    /// Fecha de modificación
    ModifiedDate {
        operator: ComparisonOperator,
        date: DateTime<Utc>,
    },

    /// Días desde última modificación
    DaysSinceModified {
        operator: ComparisonOperator,
        days: u32,
    },

    /// Nombre de archivo coincide con patrón
    NameMatches { pattern: String, regex: bool },

    /// Ruta coincide con patrón
    PathMatches { pattern: String, regex: bool },

    /// Archivo está en un directorio específico
    InDirectory { path: PathBuf, recursive: bool },

    /// Combinación AND de condiciones
    And { conditions: Vec<RuleCondition> },

    /// Combinación OR de condiciones
    Or { conditions: Vec<RuleCondition> },

    /// Negación de condición
    Not { condition: Box<RuleCondition> },
}

/// Operador de comparación
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComparisonOperator {
    Equal,
    NotEqual,
    GreaterThan,
    LessThan,
    GreaterOrEqual,
    LessOrEqual,
}

/// Acción a ejecutar cuando se cumple una regla
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleAction {
    /// Mover a directorio
    Move { destination: PathBuf },

    /// Renombrar con patrón
    Rename { pattern: RenamePattern },

    /// Comprimir archivo
    Compress { format: String },

    /// Eliminar archivo
    Delete { permanent: bool },

    /// Agregar etiquetas/tags
    Tag { tags: Vec<String> },
}

/// Regla completa (condición + acción)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchRule {
    pub name: String,
    pub description: Option<String>,
    pub enabled: bool,
    pub condition: RuleCondition,
    pub action: RuleAction,
}

/// Motor de reglas
pub struct BatchRuleEngine;

impl BatchRuleEngine {
    pub fn new() -> Self {
        Self
    }

    /// Verifica si un archivo cumple con una condición
    pub fn matches(&self, file: &FileEntry, condition: &RuleCondition) -> bool {
        let path = file.path.as_path();

        match condition {
            RuleCondition::FileSize { operator, value } => {
                self.compare_values(file.metadata.size.0, *value, operator)
            }

            RuleCondition::Extension { extensions } => {
                if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                    extensions.iter().any(|e| e.eq_ignore_ascii_case(ext))
                } else {
                    false
                }
            }

            RuleCondition::ModifiedDate { operator, date } => {
                if let Some(modified) = file.metadata.modified_time.to_datetime() {
                    match operator {
                        ComparisonOperator::GreaterThan => modified > *date,
                        ComparisonOperator::LessThan => modified < *date,
                        ComparisonOperator::GreaterOrEqual => modified >= *date,
                        ComparisonOperator::LessOrEqual => modified <= *date,
                        ComparisonOperator::Equal => modified == *date,
                        ComparisonOperator::NotEqual => modified != *date,
                    }
                } else {
                    false
                }
            }

            RuleCondition::DaysSinceModified { operator, days } => {
                if let Some(modified) = file.metadata.modified_time.to_datetime() {
                    let now = chrono::Utc::now();
                    let age_days = (now - modified).num_days() as u32;
                    self.compare_values(age_days as u64, *days as u64, operator)
                } else {
                    false
                }
            }

            RuleCondition::NameMatches { pattern, regex } => {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    if *regex {
                        if let Ok(re) = Regex::new(pattern) {
                            re.is_match(name)
                        } else {
                            false
                        }
                    } else {
                        name.contains(pattern)
                    }
                } else {
                    false
                }
            }

            RuleCondition::PathMatches { pattern, regex } => {
                let path_str = path.display().to_string();

                if *regex {
                    if let Ok(re) = Regex::new(pattern) {
                        re.is_match(&path_str)
                    } else {
                        false
                    }
                } else {
                    path_str.contains(pattern)
                }
            }

            RuleCondition::InDirectory {
                path: target,
                recursive,
            } => {
                if *recursive {
                    path.starts_with(target)
                } else {
                    path.parent().map_or(false, |p| p == target)
                }
            }

            RuleCondition::And { conditions } => conditions.iter().all(|c| self.matches(file, c)),

            RuleCondition::Or { conditions } => conditions.iter().any(|c| self.matches(file, c)),

            RuleCondition::Not { condition } => !self.matches(file, condition),
        }
    }

    /// Compara dos valores según un operador
    fn compare_values(&self, a: u64, b: u64, operator: &ComparisonOperator) -> bool {
        match operator {
            ComparisonOperator::Equal => a == b,
            ComparisonOperator::NotEqual => a != b,
            ComparisonOperator::GreaterThan => a > b,
            ComparisonOperator::LessThan => a < b,
            ComparisonOperator::GreaterOrEqual => a >= b,
            ComparisonOperator::LessOrEqual => a <= b,
        }
    }

    /// Filtra archivos que cumplen con una regla
    pub fn filter_files(&self, files: &[FileEntry], rule: &BatchRule) -> Vec<FileEntry> {
        if !rule.enabled {
            return Vec::new();
        }

        files
            .iter()
            .filter(|file| self.matches(file, &rule.condition))
            .cloned()
            .collect()
    }

    /// Aplica múltiples reglas en orden
    pub fn apply_rules(
        &self,
        files: &[FileEntry],
        rules: &[BatchRule],
    ) -> Vec<(FileEntry, RuleAction)> {
        let mut results = Vec::new();

        for file in files {
            for rule in rules.iter().filter(|r| r.enabled) {
                if self.matches(file, &rule.condition) {
                    results.push((file.clone(), rule.action.clone()));
                    break; // Solo aplicar la primera regla que coincida
                }
            }
        }

        results
    }
}

impl Default for BatchRuleEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Ejemplos de reglas predefinidas
pub struct RuleTemplates;

impl RuleTemplates {
    /// Regla: Mover archivos viejos a "Archivo"
    pub fn archive_old_files(days: u32, destination: PathBuf) -> BatchRule {
        BatchRule {
            name: "Archivar archivos viejos".to_string(),
            description: Some(format!("Mover archivos sin modificar por {} días", days)),
            enabled: true,
            condition: RuleCondition::DaysSinceModified {
                operator: ComparisonOperator::GreaterOrEqual,
                days,
            },
            action: RuleAction::Move { destination },
        }
    }

    /// Regla: Comprimir archivos grandes de logs
    pub fn compress_large_logs(min_size_mb: u64) -> BatchRule {
        BatchRule {
            name: "Comprimir logs grandes".to_string(),
            description: Some(format!(
                "Comprimir archivos .log mayores a {} MB",
                min_size_mb
            )),
            enabled: true,
            condition: RuleCondition::And {
                conditions: vec![
                    RuleCondition::Extension {
                        extensions: vec!["log".to_string()],
                    },
                    RuleCondition::FileSize {
                        operator: ComparisonOperator::GreaterThan,
                        value: min_size_mb * 1024 * 1024,
                    },
                ],
            },
            action: RuleAction::Compress {
                format: "zstd".to_string(),
            },
        }
    }

    /// Regla: Organizar fotos por fecha
    pub fn organize_photos_by_date(base_path: PathBuf) -> BatchRule {
        BatchRule {
            name: "Organizar fotos por fecha".to_string(),
            description: Some("Mover fotos a carpetas por año/mes".to_string()),
            enabled: true,
            condition: RuleCondition::Extension {
                extensions: vec![
                    "jpg".to_string(),
                    "jpeg".to_string(),
                    "png".to_string(),
                    "gif".to_string(),
                ],
            },
            action: RuleAction::Move {
                destination: base_path,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use limpiador_core::{FileMetadata, FileSize, FileTime};
    use std::path::PathBuf;

    fn create_test_file(size: u64, ext: &str) -> FileEntry {
        FileEntry {
            path: PathBuf::from(format!("/test/file.{}", ext)),
            metadata: FileMetadata {
                size: FileSize(size),
                modified_time: FileTime::now(),
                accessed_time: FileTime::now(),
                created_time: FileTime::now(),
                is_readonly: false,
                is_hidden: false,
            },
        }
    }

    #[test]
    fn test_file_size_condition() {
        let engine = BatchRuleEngine::new();
        let file = create_test_file(1024 * 1024, "txt"); // 1 MB

        let condition = RuleCondition::FileSize {
            operator: ComparisonOperator::GreaterThan,
            value: 512 * 1024, // 512 KB
        };

        assert!(engine.matches(&file, &condition));
    }

    #[test]
    fn test_extension_condition() {
        let engine = BatchRuleEngine::new();
        let file = create_test_file(1024, "txt");

        let condition = RuleCondition::Extension {
            extensions: vec!["txt".to_string(), "log".to_string()],
        };

        assert!(engine.matches(&file, &condition));
    }

    #[test]
    fn test_and_condition() {
        let engine = BatchRuleEngine::new();
        let file = create_test_file(1024 * 1024, "txt");

        let condition = RuleCondition::And {
            conditions: vec![
                RuleCondition::Extension {
                    extensions: vec!["txt".to_string()],
                },
                RuleCondition::FileSize {
                    operator: ComparisonOperator::GreaterThan,
                    value: 512 * 1024,
                },
            ],
        };

        assert!(engine.matches(&file, &condition));
    }
}
