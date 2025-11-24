/*!
# Rename Operations

Operaciones de renombrado masivo con soporte para:
- Búsqueda y reemplazo
- Patrones con variables (fecha, contador, etc.)
- Regex
- Cambio de caso
*/

use limpiador_core::{Error as CoreError, Result as CoreResult};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Patrón de renombrado
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RenamePattern {
    /// Búsqueda y reemplazo simple
    Replace {
        search: String,
        replace: String,
        case_sensitive: bool,
    },

    /// Búsqueda y reemplazo con regex
    Regex {
        pattern: String,
        replacement: String,
    },

    /// Plantilla con variables: {name}, {ext}, {date}, {counter}, {parent}
    Template { template: String },

    /// Cambiar caso
    ChangeCase { case_type: CaseType },

    /// Agregar prefijo/sufijo
    AddAffixes {
        prefix: Option<String>,
        suffix: Option<String>,
    },

    /// Eliminar caracteres
    RemoveChars { chars: String },

    /// Normalizar (quitar acentos, espacios, etc.)
    Normalize,
}

/// Tipo de caso para cambio de nombre
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseType {
    Lowercase,
    Uppercase,
    TitleCase,
    CamelCase,
    SnakeCase,
}

/// Operación de renombrado
pub struct RenameOperation {
    pattern: RenamePattern,
    counter: std::sync::Arc<std::sync::Mutex<usize>>,
}

impl RenameOperation {
    pub fn new(pattern: RenamePattern) -> Self {
        Self {
            pattern,
            counter: std::sync::Arc::new(std::sync::Mutex::new(1)),
        }
    }

    /// Aplica el patrón de renombrado a un archivo
    pub fn apply(&self, path: &Path) -> CoreResult<PathBuf> {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| CoreError::Other("Nombre de archivo inválido".to_string()))?;

        let file_stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file_name);

        let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");

        let new_name = match &self.pattern {
            RenamePattern::Replace {
                search,
                replace,
                case_sensitive,
            } => self.apply_replace(file_name, search, replace, *case_sensitive),

            RenamePattern::Regex {
                pattern,
                replacement,
            } => self.apply_regex(file_name, pattern, replacement)?,

            RenamePattern::Template { template } => {
                self.apply_template(template, file_stem, extension, path)?
            }

            RenamePattern::ChangeCase { case_type } => {
                self.apply_case_change(file_stem, extension, case_type)
            }

            RenamePattern::AddAffixes { prefix, suffix } => {
                self.apply_affixes(file_stem, extension, prefix, suffix)
            }

            RenamePattern::RemoveChars { chars } => self.apply_remove_chars(file_name, chars),

            RenamePattern::Normalize => self.apply_normalize(file_name),
        };

        let parent = path.parent().unwrap_or_else(|| Path::new(""));
        Ok(parent.join(new_name))
    }

    fn apply_replace(
        &self,
        name: &str,
        search: &str,
        replace: &str,
        case_sensitive: bool,
    ) -> String {
        if case_sensitive {
            name.replace(search, replace)
        } else {
            // Case-insensitive replacement
            let re = Regex::new(&format!("(?i){}", regex::escape(search))).unwrap();
            re.replace_all(name, replace).to_string()
        }
    }

    fn apply_regex(&self, name: &str, pattern: &str, replacement: &str) -> CoreResult<String> {
        let re =
            Regex::new(pattern).map_err(|e| CoreError::Other(format!("Regex inválida: {}", e)))?;

        Ok(re.replace_all(name, replacement).to_string())
    }

    fn apply_template(
        &self,
        template: &str,
        stem: &str,
        ext: &str,
        path: &Path,
    ) -> CoreResult<String> {
        let counter = {
            let mut c = self.counter.lock().unwrap();
            let val = *c;
            *c += 1;
            val
        };

        let parent = path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|p| p.to_str())
            .unwrap_or("unknown");

        let date = chrono::Local::now().format("%Y%m%d").to_string();
        let datetime = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();

        let result = template
            .replace("{name}", stem)
            .replace("{ext}", ext)
            .replace("{date}", &date)
            .replace("{datetime}", &datetime)
            .replace("{counter}", &format!("{:04}", counter))
            .replace("{parent}", parent);

        // Add extension if template doesn't include it
        if !ext.is_empty() && !result.ends_with(ext) {
            Ok(format!("{}.{}", result, ext))
        } else {
            Ok(result)
        }
    }

    fn apply_case_change(&self, stem: &str, ext: &str, case_type: &CaseType) -> String {
        let transformed = match case_type {
            CaseType::Lowercase => stem.to_lowercase(),
            CaseType::Uppercase => stem.to_uppercase(),
            CaseType::TitleCase => self.to_title_case(stem),
            CaseType::CamelCase => self.to_camel_case(stem),
            CaseType::SnakeCase => self.to_snake_case(stem),
        };

        if !ext.is_empty() {
            format!("{}.{}", transformed, ext.to_lowercase())
        } else {
            transformed
        }
    }

    fn apply_affixes(
        &self,
        stem: &str,
        ext: &str,
        prefix: &Option<String>,
        suffix: &Option<String>,
    ) -> String {
        let mut result = stem.to_string();

        if let Some(p) = prefix {
            result = format!("{}{}", p, result);
        }

        if let Some(s) = suffix {
            result = format!("{}{}", result, s);
        }

        if !ext.is_empty() {
            format!("{}.{}", result, ext)
        } else {
            result
        }
    }

    fn apply_remove_chars(&self, name: &str, chars: &str) -> String {
        name.chars().filter(|c| !chars.contains(*c)).collect()
    }

    fn apply_normalize(&self, name: &str) -> String {
        // Remove accents and special characters
        let normalized: String = name
            .chars()
            .map(|c| match c {
                'á' | 'à' | 'ä' | 'â' => 'a',
                'é' | 'è' | 'ë' | 'ê' => 'e',
                'í' | 'ì' | 'ï' | 'î' => 'i',
                'ó' | 'ò' | 'ö' | 'ô' => 'o',
                'ú' | 'ù' | 'ü' | 'û' => 'u',
                'ñ' => 'n',
                ' ' => '_',
                c if c.is_alphanumeric() || c == '.' || c == '_' || c == '-' => c,
                _ => '_',
            })
            .collect();

        normalized
    }

    fn to_title_case(&self, s: &str) -> String {
        s.split_whitespace()
            .map(|word| {
                let mut chars = word.chars();
                match chars.next() {
                    Some(first) => first
                        .to_uppercase()
                        .chain(chars.as_str().to_lowercase().chars())
                        .collect(),
                    None => String::new(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn to_camel_case(&self, s: &str) -> String {
        let words: Vec<&str> = s.split(|c: char| !c.is_alphanumeric()).collect();
        words
            .iter()
            .enumerate()
            .map(|(i, word)| {
                if i == 0 {
                    word.to_lowercase()
                } else {
                    let mut chars = word.chars();
                    match chars.next() {
                        Some(first) => first
                            .to_uppercase()
                            .chain(chars.as_str().to_lowercase().chars())
                            .collect(),
                        None => String::new(),
                    }
                }
            })
            .collect()
    }

    fn to_snake_case(&self, s: &str) -> String {
        s.chars()
            .map(|c| {
                if c.is_whitespace() || c == '-' {
                    '_'
                } else {
                    c.to_lowercase().next().unwrap()
                }
            })
            .collect()
    }
}

/// Resultado de renombrado
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenameResult {
    pub original_path: PathBuf,
    pub new_path: PathBuf,
    pub success: bool,
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_replace_pattern() {
        let pattern = RenamePattern::Replace {
            search: "old".to_string(),
            replace: "new".to_string(),
            case_sensitive: true,
        };

        let op = RenameOperation::new(pattern);
        let result = op.apply(Path::new("/test/old_file.txt")).unwrap();

        assert!(result.to_string_lossy().contains("new_file.txt"));
    }

    #[test]
    fn test_template_pattern() {
        let pattern = RenamePattern::Template {
            template: "{name}_{counter}".to_string(),
        };

        let op = RenameOperation::new(pattern);
        let result = op.apply(Path::new("/test/file.txt")).unwrap();

        assert!(result.to_string_lossy().contains("file_0001.txt"));
    }

    #[test]
    fn test_normalize() {
        let pattern = RenamePattern::Normalize;
        let op = RenameOperation::new(pattern);

        let result = op.apply(Path::new("/test/árchivo ñoño.txt")).unwrap();
        assert!(result.to_string_lossy().contains("archivo_nono.txt"));
    }
}
