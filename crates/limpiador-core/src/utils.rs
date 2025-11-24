/*!
# Utilities

Utilidades comunes usadas en múltiples módulos.
*/

use std::path::{Path, PathBuf};

/// Verifica si una ruta está protegida por el sistema
pub fn is_protected_path(path: &Path, protected_list: &[PathBuf]) -> bool {
    protected_list
        .iter()
        .any(|protected| path.starts_with(protected) || path == protected.as_path())
}

/// Verifica si un archivo es probable que sea del sistema
pub fn is_system_file(path: &Path) -> bool {
    #[cfg(windows)]
    {
        let path_str = path.to_string_lossy().to_lowercase();
        path_str.contains("\\windows\\")
            || path_str.contains("\\system32\\")
            || path_str.contains("\\syswow64\\")
            || path_str.contains("\\program files\\")
    }

    #[cfg(target_os = "macos")]
    {
        let path_str = path.to_string_lossy();
        path_str.starts_with("/System/")
            || path_str.starts_with("/Library/")
            || path_str.starts_with("/usr/")
            || path_str.starts_with("/bin/")
            || path_str.starts_with("/sbin/")
    }

    #[cfg(target_os = "linux")]
    {
        let path_str = path.to_string_lossy();
        path_str.starts_with("/sys/")
            || path_str.starts_with("/proc/")
            || path_str.starts_with("/dev/")
            || path_str.starts_with("/usr/")
            || path_str.starts_with("/bin/")
            || path_str.starts_with("/sbin/")
            || path_str.starts_with("/lib/")
            || path_str.starts_with("/lib64/")
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

/// Normaliza una ruta para comparaciones
pub fn normalize_path(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();

    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            std::path::Component::CurDir => {
                // Skip
            }
            _ => {
                normalized.push(component);
            }
        }
    }

    normalized
}

/// Calcula la distancia de Hamming entre dos arrays de bytes
pub fn hamming_distance(a: &[u8], b: &[u8]) -> u32 {
    if a.len() != b.len() {
        return u32::MAX;
    }

    a.iter()
        .zip(b.iter())
        .map(|(x, y)| (x ^ y).count_ones())
        .sum()
}

/// Calcula el porcentaje de similitud basado en distancia de Hamming
pub fn hamming_similarity(a: &[u8], b: &[u8]) -> f32 {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return 0.0;
    }

    let distance = hamming_distance(a, b);
    let max_distance = (a.len() * 8) as u32;

    if max_distance == 0 {
        return 0.0;
    }

    100.0 * (1.0 - (distance as f32 / max_distance as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hamming_distance() {
        assert_eq!(hamming_distance(&[0b00000000], &[0b00000000]), 0);
        assert_eq!(hamming_distance(&[0b11111111], &[0b00000000]), 8);
        assert_eq!(hamming_distance(&[0b10101010], &[0b01010101]), 8);
    }

    #[test]
    fn test_hamming_similarity() {
        assert_eq!(hamming_similarity(&[0b00000000], &[0b00000000]), 100.0);
        assert_eq!(hamming_similarity(&[0b11111111], &[0b00000000]), 0.0);
        assert_eq!(hamming_similarity(&[0b11110000], &[0b11111111]), 50.0);
    }

    #[test]
    fn test_normalize_path() {
        let path = Path::new("/foo/../bar/./baz");
        let normalized = normalize_path(path);
        assert_eq!(normalized, PathBuf::from("/bar/baz"));
    }
}
