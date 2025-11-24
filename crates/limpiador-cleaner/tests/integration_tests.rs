/*!
# Tests de integración para limpiador-cleaner

Tests end-to-end que verifican el funcionamiento completo del módulo.
*/

use limpiador_cleaner::{
    CleanCategory, CleanOptions, Cleaner, CleanerEngine, PathProtection, ProtectedPaths,
};
use std::fs;
use std::io::Write;
use tempfile::TempDir;

#[tokio::test]
async fn test_engine_lifecycle() {
    let engine = CleanerEngine::new();

    let options = CleanOptions {
        categories: vec![CleanCategory::TempFiles],
        dry_run: true,
        min_age_days: 0, // Detectar todo
        ..Default::default()
    };

    // Encontrar archivos limpiables
    let files = engine.find_cleanable(&options).await.unwrap();
    println!("Found {} cleanable files", files.len());

    // Estimar ahorros
    let savings = engine.estimate_savings(&options).await.unwrap();
    println!("Estimated savings: {} bytes", savings);

    // Limpiar en modo dry-run
    let report = engine.clean(files, &options).await.unwrap();
    println!("Report: {}", report.summary());

    assert!(report.dry_run);
}

#[tokio::test]
async fn test_temp_files_detection() {
    let temp_dir = TempDir::new().unwrap();

    // Crear algunos archivos temporales de prueba
    let temp_file1 = temp_dir.path().join("test.tmp");
    let temp_file2 = temp_dir.path().join("cache.cache");
    let normal_file = temp_dir.path().join("important.txt");

    fs::write(&temp_file1, "temporary data").unwrap();
    fs::write(&temp_file2, "cache data").unwrap();
    fs::write(&normal_file, "important data").unwrap();

    // El detector de archivos temporales debería encontrar los .tmp y .cache
    // pero no el .txt (en un directorio temporal real)
}

#[tokio::test]
async fn test_protection_system() {
    let mut protection = PathProtection::new();

    // Paths del sistema deben estar protegidos
    #[cfg(target_os = "windows")]
    {
        assert!(!protection.is_safe_to_clean(std::path::Path::new("C:\\Windows\\System32")));
        assert!(!protection.is_safe_to_clean(std::path::Path::new("C:\\Program Files\\test.exe")));
    }

    #[cfg(unix)]
    {
        assert!(!protection.is_safe_to_clean(std::path::Path::new("/usr/bin")));
        assert!(!protection.is_safe_to_clean(std::path::Path::new("/etc/passwd")));
    }

    // Agregar protección personalizada
    let custom_path = std::path::PathBuf::from("/custom/protected/dir");
    protection.add_protected_dir(custom_path.clone());

    assert!(!protection.is_safe_to_clean(&custom_path));
}

#[tokio::test]
async fn test_dry_run_doesnt_delete() {
    let temp_dir = TempDir::new().unwrap();
    let test_file = temp_dir.path().join("test.tmp");

    fs::write(&test_file, "test data").unwrap();
    assert!(test_file.exists());

    // TODO: Ejecutar limpieza en dry-run del archivo
    // y verificar que sigue existiendo

    assert!(test_file.exists(), "File should still exist after dry-run");
}

#[tokio::test]
async fn test_all_detectors_registered() {
    let engine = CleanerEngine::new();

    // Verificar que todos los detectores están registrados
    let all_categories = CleanCategory::all();
    assert_eq!(all_categories.len(), 6);

    // Cada categoría debería tener su detector
    for category in all_categories {
        let options = CleanOptions {
            categories: vec![category],
            dry_run: true,
            ..Default::default()
        };

        // No debería fallar (aunque puede encontrar 0 archivos)
        let result = engine.find_cleanable(&options).await;
        assert!(result.is_ok(), "Detector for {:?} should work", category);
    }
}

#[test]
fn test_category_metadata() {
    for category in CleanCategory::all() {
        assert!(!category.name().is_empty());
        assert!(!category.description().is_empty());
        assert!(category.safety_level() > 0);
        assert!(category.safety_level() <= 10);
    }
}

#[tokio::test]
async fn test_parallel_vs_sequential() {
    let engine = CleanerEngine::new();

    let mut options = CleanOptions::default();
    options.categories = vec![CleanCategory::TempFiles];
    options.dry_run = true;
    options.parallel = false;

    let files_seq = engine.find_cleanable(&options).await.unwrap();

    options.parallel = true;
    let files_par = engine.find_cleanable(&options).await.unwrap();

    // Ambos modos deberían encontrar la misma cantidad
    assert_eq!(files_seq.len(), files_par.len());
}

#[tokio::test]
async fn test_limit_option() {
    let engine = CleanerEngine::new();

    let mut options = CleanOptions::default();
    options.limit = Some(10);
    options.dry_run = true;

    let files = engine.find_cleanable(&options).await.unwrap();

    // No debería exceder el límite
    assert!(files.len() <= 10);
}

#[test]
fn test_protected_extensions() {
    let protected = ProtectedPaths::new();

    // Extensiones importantes deben estar protegidas
    assert!(protected.is_protected(std::path::Path::new("important.exe")));
    assert!(protected.is_protected(std::path::Path::new("document.docx")));
    assert!(protected.is_protected(std::path::Path::new("database.db")));
    assert!(protected.is_protected(std::path::Path::new("key.pem")));
}

#[tokio::test]
async fn test_report_generation() {
    let engine = CleanerEngine::new();

    let options = CleanOptions {
        categories: vec![CleanCategory::TempFiles],
        dry_run: true,
        ..Default::default()
    };

    let files = engine.find_cleanable(&options).await.unwrap();
    let report = engine.clean(files, &options).await.unwrap();

    // Verificar que el reporte tiene datos válidos
    assert!(report.stats.success_rate() >= 0.0);
    assert!(report.stats.success_rate() <= 100.0);

    // Verificar que se puede exportar
    let json = report.to_json();
    assert!(json.is_ok());

    let yaml = report.to_yaml();
    assert!(yaml.is_ok());

    // Verificar que tiene un resumen
    let summary = report.summary();
    assert!(!summary.is_empty());
}
