/*!
# Ejemplo básico de uso de limpiador-cleaner

Este ejemplo muestra cómo usar el módulo de limpieza de forma segura.
*/

use limpiador_cleaner::{CleanCategory, CleanOptions, Cleaner, CleanerEngine};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Inicializar logging
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .init();

    println!("🧹 Limpiador - Ejemplo de Limpieza Inteligente\n");

    // 1. Crear el motor de limpieza
    let engine = CleanerEngine::new();
    println!("✓ Motor de limpieza inicializado");

    // 2. Configurar opciones (SIEMPRE empezar con dry-run!)
    let options = CleanOptions {
        categories: vec![
            CleanCategory::BrowserCache,
            CleanCategory::TempFiles,
            CleanCategory::Thumbnails,
        ],
        dry_run: true,           // IMPORTANTE: no eliminar realmente
        min_age_days: 30,        // Solo archivos de más de 30 días
        strict_protection: true, // Protección máxima
        parallel: true,          // Usar paralelización
        ..Default::default()
    };

    println!("✓ Opciones configuradas:");
    println!("  - Categorías: {:?}", options.categories.len());
    println!(
        "  - Modo: {} DRY RUN",
        if options.dry_run { "✓" } else { "✗" }
    );
    println!("  - Edad mínima: {} días", options.min_age_days);
    println!();

    // 3. Estimar cuánto espacio se puede liberar
    println!("📊 Estimando espacio a liberar...");
    let estimated = engine.estimate_savings(&options).await?;
    println!("✓ Espacio estimado: {}", human_bytes(estimated));
    println!();

    // 4. Encontrar archivos limpiables
    println!("🔍 Buscando archivos limpiables...");
    let cleanable = engine.find_cleanable(&options).await?;
    println!("✓ Encontrados {} archivos limpiables", cleanable.len());
    println!();

    // 5. Mostrar algunos ejemplos
    println!("📋 Primeros 10 archivos a limpiar:");
    for (i, file) in cleanable.iter().take(10).enumerate() {
        println!(
            "  {}. {} - {} - {}",
            i + 1,
            file.category.name(),
            human_bytes(file.size),
            file.path.display()
        );
    }
    println!();

    // 6. Mostrar estadísticas por categoría
    println!("📈 Estadísticas por categoría:");
    let mut by_category = std::collections::HashMap::new();
    for file in &cleanable {
        let entry = by_category.entry(file.category).or_insert((0, 0u64));
        entry.0 += 1;
        entry.1 += file.size;
    }

    for (category, (count, size)) in by_category {
        println!(
            "  - {}: {} archivos ({})",
            category.name(),
            count,
            human_bytes(size)
        );
    }
    println!();

    // 7. Ejecutar limpieza (en modo dry-run)
    println!("🧹 Ejecutando limpieza en modo DRY RUN...");
    let report = engine.clean(cleanable, &options).await?;
    println!("✓ Limpieza completada\n");

    // 8. Mostrar reporte
    println!("📊 REPORTE DE LIMPIEZA");
    println!("{}", "=".repeat(60));
    println!("{}", report.detailed_summary());
    println!("{}", "=".repeat(60));
    println!();

    // 9. Guardar reporte en archivos
    println!("💾 Guardando reportes...");

    let json_report = report.to_json()?;
    std::fs::write("clean_report.json", json_report)?;
    println!("  ✓ Guardado: clean_report.json");

    let yaml_report = report.to_yaml()?;
    std::fs::write("clean_report.yaml", yaml_report)?;
    println!("  ✓ Guardado: clean_report.yaml");
    println!();

    // 10. Instrucciones finales
    println!("⚠️  IMPORTANTE:");
    println!("  - Este fue un DRY RUN - no se eliminó nada");
    println!("  - Revisa el reporte y los archivos listados");
    println!("  - Si todo está correcto, ejecuta con dry_run = false");
    println!();

    // Ejemplo de cómo ejecutar la limpieza real (comentado por seguridad)
    println!("💡 Para ejecutar la limpieza real:");
    println!("   let mut options = options;");
    println!("   options.dry_run = false;");
    println!("   let real_report = engine.clean(cleanable, &options).await?;");
    println!();

    Ok(())
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_idx = 0;

    while size >= 1024.0 && unit_idx < UNITS.len() - 1 {
        size /= 1024.0;
        unit_idx += 1;
    }

    if unit_idx == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else {
        format!("{:.2} {}", size, UNITS[unit_idx])
    }
}
