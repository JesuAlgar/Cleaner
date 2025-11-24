/*!
# Integration Tests for Rules Engine

Tests completos del motor de reglas incluyendo:
- Parsing YAML/JSON
- Evaluación de condiciones
- Ejecución de acciones
- Validación de reglas
*/

use chrono::Utc;
use limpiador_core::{FileEntry, FileMetadata, FileSize, FileTime};
use limpiador_rules::{Action, Condition, Rule, RuleEngine};
use std::path::PathBuf;

/// Helper para crear un FileEntry de prueba
fn create_test_file(path: &str, size_mb: u64, age_days: i64) -> FileEntry {
    FileEntry {
        path: PathBuf::from(path),
        metadata: FileMetadata {
            size: FileSize(size_mb * 1024 * 1024),
            modified: FileTime(Utc::now() - chrono::Duration::days(age_days)),
            accessed: FileTime(Utc::now() - chrono::Duration::days(age_days)),
            created: FileTime(Utc::now() - chrono::Duration::days(age_days)),
        },
    }
}

#[tokio::test]
async fn test_load_yaml_rules() {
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
    assert_eq!(engine.rules()[0].enabled, true);
}

#[tokio::test]
async fn test_load_json_rules() {
    let json = r#"{
  "rules": [
    {
      "name": "JSON rule",
      "enabled": true,
      "conditions": [
        { "type": "extension", "value": ".pdf" }
      ],
      "actions": [
        { "type": "quarantine" }
      ]
    }
  ]
}"#;

    let mut engine = RuleEngine::new();
    engine.load_from_json(json).unwrap();

    assert_eq!(engine.rules().len(), 1);
    assert_eq!(engine.rules()[0].name, "JSON rule");
}

#[tokio::test]
async fn test_condition_extension() {
    let engine = RuleEngine::new();
    let file = create_test_file("document.pdf", 10, 30);

    let condition = Condition::Extension {
        value: ".pdf".to_string(),
    };
    assert!(engine.evaluate_condition(&file, &condition).unwrap());

    let condition = Condition::Extension {
        value: ".txt".to_string(),
    };
    assert!(!engine.evaluate_condition(&file, &condition).unwrap());
}

#[tokio::test]
async fn test_condition_size_gt() {
    let engine = RuleEngine::new();
    let file = create_test_file("large.bin", 500, 30); // 500 MB

    let condition = Condition::SizeGt {
        value: "100MB".to_string(),
    };
    assert!(engine.evaluate_condition(&file, &condition).unwrap());

    let condition = Condition::SizeGt {
        value: "1GB".to_string(),
    };
    assert!(!engine.evaluate_condition(&file, &condition).unwrap());
}

#[tokio::test]
async fn test_condition_size_lt() {
    let engine = RuleEngine::new();
    let file = create_test_file("small.txt", 5, 30); // 5 MB

    let condition = Condition::SizeLt {
        value: "10MB".to_string(),
    };
    assert!(engine.evaluate_condition(&file, &condition).unwrap());

    let condition = Condition::SizeLt {
        value: "1MB".to_string(),
    };
    assert!(!engine.evaluate_condition(&file, &condition).unwrap());
}

#[tokio::test]
async fn test_condition_age_days() {
    let engine = RuleEngine::new();
    let file = create_test_file("old.txt", 10, 100); // 100 días

    let condition = Condition::AgeDays { value: 90 };
    assert!(engine.evaluate_condition(&file, &condition).unwrap());

    let condition = Condition::AgeDays { value: 120 };
    assert!(!engine.evaluate_condition(&file, &condition).unwrap());
}

#[tokio::test]
async fn test_condition_path_pattern() {
    let engine = RuleEngine::new();
    let file = create_test_file("/home/user/Downloads/file.zip", 10, 30);

    let condition = Condition::PathPattern {
        value: "*/Downloads/*".to_string(),
    };
    assert!(engine.evaluate_condition(&file, &condition).unwrap());

    let condition = Condition::PathPattern {
        value: "*/Documents/*".to_string(),
    };
    assert!(!engine.evaluate_condition(&file, &condition).unwrap());
}

#[tokio::test]
async fn test_matches_rule_all_conditions() {
    let mut engine = RuleEngine::new();

    let rule = Rule {
        name: "Test rule".to_string(),
        enabled: true,
        conditions: vec![
            Condition::Extension {
                value: ".psd".to_string(),
            },
            Condition::SizeGt {
                value: "100MB".to_string(),
            },
            Condition::AgeDays { value: 90 },
        ],
        actions: vec![Action::Delete],
    };

    engine.add_rule(rule);

    // Archivo que cumple todas las condiciones
    let matching_file = FileEntry {
        path: PathBuf::from("design.psd"),
        metadata: FileMetadata {
            size: FileSize(200 * 1024 * 1024), // 200 MB
            modified: FileTime(Utc::now() - chrono::Duration::days(100)),
            accessed: FileTime(Utc::now() - chrono::Duration::days(100)),
            created: FileTime(Utc::now() - chrono::Duration::days(100)),
        },
    };

    assert!(engine
        .matches_rule(&matching_file, &engine.rules()[0])
        .unwrap());

    // Archivo que NO cumple todas las condiciones (muy reciente)
    let non_matching_file = FileEntry {
        path: PathBuf::from("new_design.psd"),
        metadata: FileMetadata {
            size: FileSize(200 * 1024 * 1024), // 200 MB
            modified: FileTime(Utc::now() - chrono::Duration::days(30)), // Solo 30 días
            accessed: FileTime(Utc::now() - chrono::Duration::days(30)),
            created: FileTime(Utc::now() - chrono::Duration::days(30)),
        },
    };

    assert!(!engine
        .matches_rule(&non_matching_file, &engine.rules()[0])
        .unwrap());
}

#[tokio::test]
async fn test_apply_rules_dry_run() {
    let mut engine = RuleEngine::new();

    let rule = Rule {
        name: "Compress large files".to_string(),
        enabled: true,
        conditions: vec![Condition::SizeGt {
            value: "50MB".to_string(),
        }],
        actions: vec![Action::Compress {
            format: "zstd".to_string(),
            level: 7,
        }],
    };

    engine.add_rule(rule);

    let files = vec![
        create_test_file("large1.bin", 100, 30),
        create_test_file("large2.bin", 200, 60),
        create_test_file("small.txt", 1, 10), // No debería cumplir la regla
    ];

    let report = engine.apply_rules(&files, true).await.unwrap();

    assert_eq!(report.total_files_processed, 3);
    assert_eq!(report.total_rules_matched, 2); // Solo los 2 archivos grandes
    assert_eq!(report.results.len(), 2);

    // Verificar que todos los resultados fueron exitosos
    for result in &report.results {
        assert!(result.success);
        assert!(result.error.is_none());
    }
}

#[tokio::test]
async fn test_validate_rule_valid() {
    let engine = RuleEngine::new();

    let valid_rule = Rule {
        name: "Valid rule".to_string(),
        enabled: true,
        conditions: vec![Condition::Extension {
            value: ".txt".to_string(),
        }],
        actions: vec![Action::Delete],
    };

    assert!(engine.validate_rule(&valid_rule).is_ok());
}

#[tokio::test]
async fn test_validate_rule_no_name() {
    let engine = RuleEngine::new();

    let no_name = Rule {
        name: "".to_string(),
        enabled: true,
        conditions: vec![Condition::Extension {
            value: ".txt".to_string(),
        }],
        actions: vec![Action::Delete],
    };

    assert!(engine.validate_rule(&no_name).is_err());
}

#[tokio::test]
async fn test_validate_rule_no_conditions() {
    let engine = RuleEngine::new();

    let no_conditions = Rule {
        name: "No conditions".to_string(),
        enabled: true,
        conditions: vec![],
        actions: vec![Action::Delete],
    };

    assert!(engine.validate_rule(&no_conditions).is_err());
}

#[tokio::test]
async fn test_validate_rule_no_actions() {
    let engine = RuleEngine::new();

    let no_actions = Rule {
        name: "No actions".to_string(),
        enabled: true,
        conditions: vec![Condition::Extension {
            value: ".txt".to_string(),
        }],
        actions: vec![],
    };

    assert!(engine.validate_rule(&no_actions).is_err());
}

#[tokio::test]
async fn test_validate_rule_invalid_compression_format() {
    let engine = RuleEngine::new();

    let invalid_format = Rule {
        name: "Invalid format".to_string(),
        enabled: true,
        conditions: vec![Condition::Extension {
            value: ".txt".to_string(),
        }],
        actions: vec![Action::Compress {
            format: "unknown".to_string(),
            level: 5,
        }],
    };

    assert!(engine.validate_rule(&invalid_format).is_err());
}

#[tokio::test]
async fn test_validate_rule_invalid_compression_level() {
    let engine = RuleEngine::new();

    let invalid_level = Rule {
        name: "Invalid level".to_string(),
        enabled: true,
        conditions: vec![Condition::Extension {
            value: ".txt".to_string(),
        }],
        actions: vec![Action::Compress {
            format: "zstd".to_string(),
            level: 100, // Fuera de rango
        }],
    };

    assert!(engine.validate_rule(&invalid_level).is_err());
}

#[tokio::test]
async fn test_multiple_rules_priority() {
    let mut engine = RuleEngine::new();

    // Regla 1: Comprimir PSDs grandes
    let rule1 = Rule {
        name: "Compress PSDs".to_string(),
        enabled: true,
        conditions: vec![
            Condition::Extension {
                value: ".psd".to_string(),
            },
            Condition::SizeGt {
                value: "100MB".to_string(),
            },
        ],
        actions: vec![Action::Compress {
            format: "zstd".to_string(),
            level: 7,
        }],
    };

    // Regla 2: Mover archivos antiguos
    let rule2 = Rule {
        name: "Archive old files".to_string(),
        enabled: true,
        conditions: vec![Condition::AgeDays { value: 90 }],
        actions: vec![Action::Move {
            destination: "/archive".to_string(),
        }],
    };

    engine.add_rule(rule1);
    engine.add_rule(rule2);

    // Archivo que cumple AMBAS reglas
    let file = FileEntry {
        path: PathBuf::from("old_design.psd"),
        metadata: FileMetadata {
            size: FileSize(200 * 1024 * 1024), // 200 MB
            modified: FileTime(Utc::now() - chrono::Duration::days(100)),
            accessed: FileTime(Utc::now() - chrono::Duration::days(100)),
            created: FileTime(Utc::now() - chrono::Duration::days(100)),
        },
    };

    let files = vec![file];
    let report = engine.apply_rules(&files, true).await.unwrap();

    // Debe coincidir con ambas reglas
    assert_eq!(report.total_rules_matched, 2);
}

#[tokio::test]
async fn test_disabled_rule_not_executed() {
    let mut engine = RuleEngine::new();

    let disabled_rule = Rule {
        name: "Disabled rule".to_string(),
        enabled: false, // Deshabilitada
        conditions: vec![Condition::Extension {
            value: ".txt".to_string(),
        }],
        actions: vec![Action::Delete],
    };

    engine.add_rule(disabled_rule);

    let file = create_test_file("test.txt", 10, 30);
    let files = vec![file];

    let report = engine.apply_rules(&files, true).await.unwrap();

    // No debería haber coincidencias porque la regla está deshabilitada
    assert_eq!(report.total_rules_matched, 0);
}

#[tokio::test]
async fn test_complex_yaml_rules() {
    let yaml = r#"
rules:
  - name: "Archive old videos"
    enabled: true
    conditions:
      - type: extension
        value: ".mp4"
      - type: size_gt
        value: "500MB"
      - type: age_days
        value: 180
    actions:
      - type: compress
        format: "zstd"
        level: 3
      - type: move
        destination: "/archive/videos"

  - name: "Clean temp files"
    enabled: true
    conditions:
      - type: path_pattern
        value: "*/temp/*"
      - type: age_days
        value: 7
    actions:
      - type: delete
"#;

    let mut engine = RuleEngine::new();
    engine.load_from_yaml(yaml).unwrap();

    assert_eq!(engine.rules().len(), 2);

    // Validar todas las reglas
    for rule in engine.rules() {
        assert!(engine.validate_rule(rule).is_ok());
    }
}

#[tokio::test]
async fn test_execution_report_statistics() {
    let mut engine = RuleEngine::new();

    let rule = Rule {
        name: "Test rule".to_string(),
        enabled: true,
        conditions: vec![Condition::Extension {
            value: ".txt".to_string(),
        }],
        actions: vec![Action::Delete],
    };

    engine.add_rule(rule);

    let files = vec![
        create_test_file("file1.txt", 10, 30),
        create_test_file("file2.txt", 20, 60),
        create_test_file("file3.pdf", 15, 45), // No coincide
    ];

    let report = engine.apply_rules(&files, true).await.unwrap();

    assert_eq!(report.total_files_processed, 3);
    assert_eq!(report.total_rules_matched, 2);

    // Verificar iteradores
    let successful: Vec<_> = report.successful_results().collect();
    assert_eq!(successful.len(), 2);

    let failed: Vec<_> = report.failed_results().collect();
    assert_eq!(failed.len(), 0);
}
