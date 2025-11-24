/*!
# Example: Basic Rules Engine Usage

Este ejemplo demuestra cómo usar el motor de reglas de Limpiador
para automatizar tareas de limpieza y organización.
*/

use chrono::Utc;
use limpiador_core::{FileEntry, FileMetadata, FileSize, FileTime};
use limpiador_rules::{Action, Condition, Rule, RuleEngine};
use std::path::PathBuf;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    println!("=== Limpiador Rules Engine - Basic Usage ===\n");

    // 1. Crear motor de reglas
    let mut engine = RuleEngine::new();

    // 2. Cargar reglas desde YAML
    let yaml_rules = r#"
rules:
  - name: "Compress old PSD files"
    enabled: true
    conditions:
      - type: extension
        value: ".psd"
      - type: size_gt
        value: "250MB"
      - type: age_days
        value: 180
    actions:
      - type: compress
        format: "zstd"
        level: 7

  - name: "Clean old downloads"
    enabled: true
    conditions:
      - type: path_pattern
        value: "*/Downloads/*"
      - type: age_days
        value: 90
    actions:
      - type: quarantine

  - name: "Archive large video files"
    enabled: true
    conditions:
      - type: extension
        value: ".mp4"
      - type: size_gt
        value: "1GB"
    actions:
      - type: move
        destination: "/archive/videos"
"#;

    println!("📄 Loading rules from YAML...");
    engine.load_from_yaml(yaml_rules)?;
    println!("✅ Loaded {} rules\n", engine.rules().len());

    // 3. Validar reglas
    println!("🔍 Validating rules...");
    for rule in engine.rules() {
        match engine.validate_rule(rule) {
            Ok(_) => println!("  ✓ Rule '{}' is valid", rule.name),
            Err(e) => println!("  ✗ Rule '{}' is invalid: {}", rule.name, e),
        }
    }
    println!();

    // 4. Crear archivos de prueba
    println!("📦 Creating test files...");
    let test_files = vec![
        // Archivo PSD grande y antiguo (cumple regla 1)
        FileEntry {
            path: PathBuf::from("/home/user/designs/old_project.psd"),
            metadata: FileMetadata {
                size: FileSize(300 * 1024 * 1024), // 300 MB
                modified: FileTime(Utc::now() - chrono::Duration::days(200)),
                accessed: FileTime(Utc::now() - chrono::Duration::days(200)),
                created: FileTime(Utc::now() - chrono::Duration::days(200)),
            },
        },
        // Descarga antigua (cumple regla 2)
        FileEntry {
            path: PathBuf::from("/home/user/Downloads/old_installer.exe"),
            metadata: FileMetadata {
                size: FileSize(50 * 1024 * 1024), // 50 MB
                modified: FileTime(Utc::now() - chrono::Duration::days(120)),
                accessed: FileTime(Utc::now() - chrono::Duration::days(120)),
                created: FileTime(Utc::now() - chrono::Duration::days(120)),
            },
        },
        // Video grande (cumple regla 3)
        FileEntry {
            path: PathBuf::from("/home/user/videos/movie.mp4"),
            metadata: FileMetadata {
                size: FileSize(2 * 1024 * 1024 * 1024), // 2 GB
                modified: FileTime(Utc::now() - chrono::Duration::days(30)),
                accessed: FileTime(Utc::now() - chrono::Duration::days(30)),
                created: FileTime(Utc::now() - chrono::Duration::days(30)),
            },
        },
        // Archivo reciente (no cumple ninguna regla)
        FileEntry {
            path: PathBuf::from("/home/user/documents/report.pdf"),
            metadata: FileMetadata {
                size: FileSize(5 * 1024 * 1024), // 5 MB
                modified: FileTime(Utc::now() - chrono::Duration::days(5)),
                accessed: FileTime(Utc::now() - chrono::Duration::days(5)),
                created: FileTime(Utc::now() - chrono::Duration::days(5)),
            },
        },
    ];

    println!("  Created {} test files\n", test_files.len());

    // 5. Verificar qué archivos cumplen cada regla
    println!("🎯 Checking which files match which rules...\n");
    for file in &test_files {
        println!("  File: {}", file.path.display());
        for rule in engine.rules() {
            if engine.matches_rule(file, rule)? {
                println!("    ✓ Matches rule: '{}'", rule.name);
            }
        }
        println!();
    }

    // 6. Ejecutar reglas en modo DRY-RUN
    println!("🔬 Running rules in DRY-RUN mode...\n");
    let report = engine.apply_rules(&test_files, true).await?;

    println!("📊 Execution Report:");
    println!("  Total files processed: {}", report.total_files_processed);
    println!("  Total rules matched: {}", report.total_rules_matched);
    println!(
        "  Total actions (would be) executed: {}",
        report.total_actions_executed
    );
    println!();

    println!("📋 Detailed Results:");
    for result in &report.results {
        if result.success {
            println!("  ✓ {}", result.file_path.display());
            println!("    Rule: {}", result.rule_name);
            println!("    Actions: {}", result.actions_executed.join(", "));
        } else {
            println!("  ✗ {}", result.file_path.display());
            println!("    Error: {:?}", result.error);
        }
        println!();
    }

    // 7. Ejemplo de crear regla programáticamente
    println!("🛠️  Creating rule programmatically...");
    let custom_rule = Rule {
        name: "Delete temp files older than 7 days".to_string(),
        enabled: true,
        conditions: vec![
            Condition::PathPattern {
                value: "*/temp/*".to_string(),
            },
            Condition::AgeDays { value: 7 },
        ],
        actions: vec![Action::Delete],
    };

    if engine.validate_rule(&custom_rule).is_ok() {
        println!("  ✓ Custom rule is valid");
    }

    // 8. Ejemplo de carga desde JSON
    println!("\n📄 Loading rules from JSON...");
    let json_rules = r#"{
  "rules": [
    {
      "name": "Compress large images",
      "enabled": true,
      "conditions": [
        { "type": "extension", "value": ".jpg" },
        { "type": "size_gt", "value": "10MB" }
      ],
      "actions": [
        { "type": "compress", "format": "zstd", "level": 5 }
      ]
    }
  ]
}"#;

    let mut json_engine = RuleEngine::new();
    json_engine.load_from_json(json_rules)?;
    println!("  ✓ Loaded {} rules from JSON\n", json_engine.rules().len());

    println!("=== Example completed successfully! ===");

    Ok(())
}
