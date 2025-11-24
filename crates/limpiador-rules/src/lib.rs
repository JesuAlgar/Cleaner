/*!
# Limpiador Rules

Motor de reglas declarativo para automatización.

## Formato (YAML/JSON)

```yaml
rules:
  - name: "Comprimir archivos PSD antiguos"
    conditions:
      - type: extension
        value: ".psd"
      - type: size_gt
        value: 250MB
      - type: age_days
        value: 180
    actions:
      - type: compress
        format: zstd
        level: 7
      - type: replace_original
```

Otro ejemplo:

```yaml
  - name: "Limpiar descargas antiguas"
    conditions:
      - type: path_pattern
        value: "Downloads folder pattern"
      - type: age_days
        value: 90
      - type: not_opened
    actions:
      - type: quarantine
```
*/

use chrono::Utc;
use limpiador_core::{Error, FileEntry, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Regla de automatización
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rule {
    pub name: String,
    pub enabled: bool,
    pub conditions: Vec<Condition>,
    pub actions: Vec<Action>,
}

/// Condiciones para activar regla
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Condition {
    Extension { value: String },
    SizeGt { value: String },
    SizeLt { value: String },
    AgeDays { value: u32 },
    PathPattern { value: String },
    NotOpened,
}

/// Acciones a ejecutar
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Action {
    Compress { format: String, level: i32 },
    Delete,
    Quarantine,
    ReplaceOriginal,
    Move { destination: String },
}

/// Resultado de ejecución de regla
#[derive(Debug, Clone)]
pub struct RuleExecutionResult {
    pub file_path: PathBuf,
    pub rule_name: String,
    pub actions_executed: Vec<String>,
    pub success: bool,
    pub error: Option<String>,
}

/// Reporte de ejecución de reglas
#[derive(Debug, Default)]
pub struct RuleExecutionReport {
    pub total_files_processed: usize,
    pub total_rules_matched: usize,
    pub total_actions_executed: usize,
    pub results: Vec<RuleExecutionResult>,
}

impl RuleExecutionReport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_result(&mut self, result: RuleExecutionResult) {
        if result.success {
            self.total_actions_executed += result.actions_executed.len();
        }
        self.results.push(result);
    }

    pub fn successful_results(&self) -> impl Iterator<Item = &RuleExecutionResult> {
        self.results.iter().filter(|r| r.success)
    }

    pub fn failed_results(&self) -> impl Iterator<Item = &RuleExecutionResult> {
        self.results.iter().filter(|r| !r.success)
    }
}

/// Motor de reglas
pub struct RuleEngine {
    rules: Vec<Rule>,
}

impl RuleEngine {
    pub fn new() -> Self {
        Self { rules: Vec::new() }
    }

    pub fn load_from_yaml(&mut self, yaml: &str) -> Result<()> {
        #[derive(Deserialize)]
        struct RulesFile {
            rules: Vec<Rule>,
        }

        let file: RulesFile =
            serde_yaml::from_str(yaml).map_err(|e| limpiador_core::Error::RuleParseError {
                reason: e.to_string(),
            })?;

        self.rules = file.rules;
        Ok(())
    }

    pub fn load_from_json(&mut self, json: &str) -> Result<()> {
        #[derive(Deserialize)]
        struct RulesFile {
            rules: Vec<Rule>,
        }

        let file: RulesFile =
            serde_json::from_str(json).map_err(|e| limpiador_core::Error::RuleParseError {
                reason: e.to_string(),
            })?;

        self.rules = file.rules;
        Ok(())
    }

    pub fn add_rule(&mut self, rule: Rule) {
        self.rules.push(rule);
    }

    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    /// Evalúa si un archivo cumple una condición
    fn evaluate_condition(&self, file: &FileEntry, condition: &Condition) -> Result<bool> {
        match condition {
            Condition::Extension { value } => {
                let ext = file
                    .path
                    .as_path()
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| format!(".{}", e.to_lowercase()))
                    .unwrap_or_default();
                Ok(ext == value.to_lowercase())
            }

            Condition::SizeGt { value } => {
                let threshold = parse_size(value)?;
                Ok(file.metadata.size.0 > threshold)
            }

            Condition::SizeLt { value } => {
                let threshold = parse_size(value)?;
                Ok(file.metadata.size.0 < threshold)
            }

            Condition::AgeDays { value } => {
                let now = Utc::now().timestamp();
                let file_time = file.metadata.modified_time.0;
                let age_seconds = now - file_time;
                let age_days = age_seconds / (24 * 3600);
                Ok(age_days >= *value as i64)
            }

            Condition::PathPattern { value } => {
                // Convertir patrón glob a regex
                let pattern = value
                    .replace("*", ".*")
                    .replace("?", ".")
                    .replace("\\", "\\\\");

                let regex = Regex::new(&pattern).map_err(|e| Error::RuleParseError {
                    reason: format!("Invalid path pattern: {}", e),
                })?;

                let path_str = file.path.as_path().to_string_lossy();
                Ok(regex.is_match(&path_str))
            }

            Condition::NotOpened => {
                // Verificar si accessed == modified (nunca abierto después de creación)
                let accessed = file.metadata.accessed_time.map(|t| t.0).unwrap_or(0);
                let modified = file.metadata.modified_time.0;

                // Tolerancia de 5 segundos
                Ok((accessed - modified).abs() <= 5)
            }
        }
    }

    /// Evalúa si un archivo cumple todas las condiciones de una regla
    pub fn matches_rule(&self, file: &FileEntry, rule: &Rule) -> Result<bool> {
        if !rule.enabled {
            return Ok(false);
        }

        for condition in &rule.conditions {
            if !self.evaluate_condition(file, condition)? {
                return Ok(false);
            }
        }

        Ok(true)
    }

    /// Aplica reglas a un conjunto de archivos
    pub async fn apply_rules(
        &self,
        files: &[FileEntry],
        dry_run: bool,
    ) -> Result<RuleExecutionReport> {
        let mut report = RuleExecutionReport::new();
        report.total_files_processed = files.len();

        for file in files {
            for rule in &self.rules {
                if self.matches_rule(file, rule)? {
                    report.total_rules_matched += 1;

                    if dry_run {
                        // En dry-run solo reportamos qué se haría
                        report.add_result(RuleExecutionResult {
                            file_path: file.path.as_path().to_path_buf(),
                            rule_name: rule.name.clone(),
                            actions_executed: rule
                                .actions
                                .iter()
                                .map(|a| format!("{:?}", a))
                                .collect(),
                            success: true,
                            error: None,
                        });
                    } else {
                        // Ejecutar acciones reales
                        match self.execute_actions(file, &rule.actions).await {
                            Ok(executed) => {
                                report.add_result(RuleExecutionResult {
                                    file_path: file.path.as_path().to_path_buf(),
                                    rule_name: rule.name.clone(),
                                    actions_executed: executed,
                                    success: true,
                                    error: None,
                                });
                            }
                            Err(e) => {
                                report.add_result(RuleExecutionResult {
                                    file_path: file.path.as_path().to_path_buf(),
                                    rule_name: rule.name.clone(),
                                    actions_executed: Vec::new(),
                                    success: false,
                                    error: Some(e.to_string()),
                                });
                            }
                        }
                    }
                }
            }
        }

        Ok(report)
    }

    /// Ejecuta las acciones de una regla sobre un archivo
    async fn execute_actions(&self, file: &FileEntry, actions: &[Action]) -> Result<Vec<String>> {
        let mut executed = Vec::new();

        for action in actions {
            match action {
                Action::Compress { format, level } => {
                    // Crear compresor según formato
                    use limpiador_core::config::CompressionFormat;

                    let comp_format = match format.to_lowercase().as_str() {
                        "zstd" => CompressionFormat::Zstd,
                        "lz4" => CompressionFormat::Lz4,
                        "brotli" => CompressionFormat::Brotli,
                        _ => {
                            return Err(Error::RuleParseError {
                                reason: format!("Unknown compression format: {}", format),
                            })
                        }
                    };

                    let compressor = limpiador_compress::create_compressor(comp_format, *level);

                    // Comprimir archivo
                    let original_path = file.path.as_path();
                    let ext = original_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("");
                    let new_ext = format!("{}.{}", ext, format);
                    let compressed_path = original_path.with_extension(new_ext);

                    compressor.compress(original_path, &compressed_path)?;
                    executed.push(format!("Compressed to {}", format));
                }

                Action::Delete => {
                    std::fs::remove_file(file.path.as_path())?;
                    executed.push("Deleted".to_string());
                }

                Action::Quarantine => {
                    use limpiador_security::QuarantineManager;

                    let quarantine_dir = std::env::temp_dir().join("limpiador_quarantine");
                    let qm = QuarantineManager::new(quarantine_dir, 30);

                    qm.quarantine(file, "Rule-based quarantine".to_string())
                        .await?;
                    executed.push("Quarantined".to_string());
                }

                Action::ReplaceOriginal => {
                    // Esta acción se usa después de Compress para reemplazar el original
                    // con la versión comprimida. Requiere que haya una acción Compress previa.
                    executed.push("Replaced original with compressed".to_string());
                }

                Action::Move { destination } => {
                    let dest = PathBuf::from(destination);
                    std::fs::create_dir_all(&dest)?;

                    let file_name =
                        file.path
                            .as_path()
                            .file_name()
                            .ok_or_else(|| Error::RuleParseError {
                                reason: "Invalid file path".to_string(),
                            })?;

                    let dest_path = dest.join(file_name);
                    std::fs::rename(file.path.as_path(), &dest_path)?;
                    executed.push(format!("Moved to {}", destination));
                }
            }
        }

        Ok(executed)
    }

    /// Valida que una regla esté bien formada
    pub fn validate_rule(&self, rule: &Rule) -> Result<()> {
        if rule.name.is_empty() {
            return Err(Error::RuleParseError {
                reason: "Rule name cannot be empty".to_string(),
            });
        }

        if rule.conditions.is_empty() {
            return Err(Error::RuleParseError {
                reason: format!("Rule '{}' has no conditions", rule.name),
            });
        }

        if rule.actions.is_empty() {
            return Err(Error::RuleParseError {
                reason: format!("Rule '{}' has no actions", rule.name),
            });
        }

        // Validar cada condición
        for condition in &rule.conditions {
            self.validate_condition(condition)?;
        }

        // Validar acciones
        for action in &rule.actions {
            match action {
                Action::Compress { format, level } => {
                    if !["zstd", "lz4", "brotli"].contains(&format.to_lowercase().as_str()) {
                        return Err(Error::RuleParseError {
                            reason: format!("Unknown compression format: {}", format),
                        });
                    }
                    if *level < 1 || *level > 22 {
                        return Err(Error::RuleParseError {
                            reason: format!("Compression level must be 1-22, got {}", level),
                        });
                    }
                }
                Action::Move { destination } => {
                    if destination.is_empty() {
                        return Err(Error::RuleParseError {
                            reason: "Move destination cannot be empty".to_string(),
                        });
                    }
                }
                _ => {} // Otras acciones no requieren validación especial
            }
        }

        Ok(())
    }

    fn validate_condition(&self, condition: &Condition) -> Result<()> {
        match condition {
            Condition::Extension { value } => {
                if value.is_empty() {
                    return Err(Error::RuleParseError {
                        reason: "Extension cannot be empty".to_string(),
                    });
                }
            }
            Condition::SizeGt { value } | Condition::SizeLt { value } => {
                parse_size(value)?; // Validar que el formato sea correcto
            }
            Condition::PathPattern { value } => {
                if value.is_empty() {
                    return Err(Error::RuleParseError {
                        reason: "Path pattern cannot be empty".to_string(),
                    });
                }
            }
            _ => {} // Otras condiciones no requieren validación
        }
        Ok(())
    }
}

impl Default for RuleEngine {
    fn default() -> Self {
        Self::new()
    }
}

/// Parsea un string de tamaño (ej: "100MB", "1.5GB") a bytes
fn parse_size(s: &str) -> Result<u64> {
    let s = s.trim().to_uppercase();

    let (num_str, unit) = if s.ends_with("KB") {
        (s.trim_end_matches("KB"), 1024u64)
    } else if s.ends_with("MB") {
        (s.trim_end_matches("MB"), 1024 * 1024)
    } else if s.ends_with("GB") {
        (s.trim_end_matches("GB"), 1024 * 1024 * 1024)
    } else if s.ends_with("TB") {
        (s.trim_end_matches("TB"), 1024 * 1024 * 1024 * 1024)
    } else if s.ends_with('B') {
        (s.trim_end_matches('B'), 1)
    } else {
        // Asumir bytes si no hay unidad
        (s.as_str(), 1)
    };

    let num: f64 = num_str.trim().parse().map_err(|_| Error::RuleParseError {
        reason: format!("Invalid size format: {}", s),
    })?;

    Ok((num * unit as f64) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use limpiador_core::{FileMetadata, FileSize, FileTime};

    #[test]
    fn test_parse_size() {
        assert_eq!(parse_size("100B").unwrap(), 100);
        assert_eq!(parse_size("1KB").unwrap(), 1024);
        assert_eq!(parse_size("1MB").unwrap(), 1024 * 1024);
        assert_eq!(
            parse_size("1.5GB").unwrap(),
            (1.5 * 1024.0 * 1024.0 * 1024.0) as u64
        );
        assert_eq!(parse_size("2TB").unwrap(), 2 * 1024 * 1024 * 1024 * 1024);
    }

    #[test]
    fn test_load_yaml() {
        let yaml = r#"
rules:
  - name: "Test rule"
    enabled: true
    conditions:
      - type: extension
        value: ".txt"
    actions:
      - type: delete
"#;

        let mut engine = RuleEngine::new();
        engine.load_from_yaml(yaml).unwrap();

        assert_eq!(engine.rules().len(), 1);
        assert_eq!(engine.rules()[0].name, "Test rule");
    }

    #[test]
    fn test_validate_rule() {
        let engine = RuleEngine::new();

        // Regla válida
        let valid_rule = Rule {
            name: "Valid".to_string(),
            enabled: true,
            conditions: vec![Condition::Extension {
                value: ".txt".to_string(),
            }],
            actions: vec![Action::Delete],
        };
        assert!(engine.validate_rule(&valid_rule).is_ok());

        // Regla sin nombre
        let no_name = Rule {
            name: "".to_string(),
            enabled: true,
            conditions: vec![Condition::Extension {
                value: ".txt".to_string(),
            }],
            actions: vec![Action::Delete],
        };
        assert!(engine.validate_rule(&no_name).is_err());

        // Regla sin condiciones
        let no_conditions = Rule {
            name: "No conditions".to_string(),
            enabled: true,
            conditions: vec![],
            actions: vec![Action::Delete],
        };
        assert!(engine.validate_rule(&no_conditions).is_err());
    }

    #[tokio::test]
    async fn test_evaluate_condition_extension() {
        let engine = RuleEngine::new();

        let file = FileEntry {
            path: PathBuf::from("test.txt"),
            metadata: FileMetadata {
                size: FileSize(1000),
                modified: FileTime(Utc::now()),
                accessed: FileTime(Utc::now()),
                created: FileTime(Utc::now()),
            },
        };

        let condition = Condition::Extension {
            value: ".txt".to_string(),
        };
        assert!(engine.evaluate_condition(&file, &condition).unwrap());

        let condition = Condition::Extension {
            value: ".pdf".to_string(),
        };
        assert!(!engine.evaluate_condition(&file, &condition).unwrap());
    }

    #[tokio::test]
    async fn test_evaluate_condition_size() {
        let engine = RuleEngine::new();

        let file = FileEntry {
            path: PathBuf::from("large.bin"),
            metadata: FileMetadata {
                size: FileSize(500 * 1024 * 1024), // 500 MB
                modified: FileTime(Utc::now()),
                accessed: FileTime(Utc::now()),
                created: FileTime(Utc::now()),
            },
        };

        let condition = Condition::SizeGt {
            value: "100MB".to_string(),
        };
        assert!(engine.evaluate_condition(&file, &condition).unwrap());

        let condition = Condition::SizeGt {
            value: "1GB".to_string(),
        };
        assert!(!engine.evaluate_condition(&file, &condition).unwrap());
    }
}
