/*!
# Limpiador CLI

Interfaz de lÃ­nea de comandos completa y funcional para Limpiador.
*/

use clap::{Parser, Subcommand};
use colored::Colorize;
use dialoguer::Confirm;
use indicatif::{ProgressBar, ProgressStyle};
use std::path::PathBuf;
use std::time::Instant;

// Imports de los mÃ³dulos de limpiador
use limpiador_cleaner::{CleanCategory, CleanOptions, Cleaner, CleanerEngine};
use limpiador_compress::create_compressor;
use limpiador_core::config::CompressionFormat;
use limpiador_core::FileType;
use limpiador_db::{Database, SqliteDatabase};
use limpiador_dedup::{DuplicateFinder, ExactDuplicateFinder};
use limpiador_indexer::{HashOptions, Hasher, Scanner};
use limpiador_security::QuarantineManager;
use limpiador_similar::{ImageSimilarityFinder, SimilarityFinder};
use sysinfo::{Disks, System};

#[derive(Parser)]
#[command(name = "limpiador")]
#[command(about = "ðŸ§¹ La mejor aplicaciÃ³n de limpieza de disco open source", long_about = None)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Nivel de verbosidad (-v, -vv, -vvv)
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,

    /// No usar colores en la salida
    #[arg(long, global = true)]
    no_color: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Escanear directorio e indexar archivos
    Scan {
        /// Ruta a escanear
        #[arg(value_name = "PATH")]
        path: PathBuf,

        /// Escaneo incremental
        #[arg(short, long)]
        incremental: bool,

        /// Calcular hashes
        #[arg(long)]
        compute_hashes: bool,

        /// Base de datos para guardar resultados
        #[arg(short, long, default_value = "limpiador.db")]
        database: PathBuf,
    },

    /// Buscar duplicados exactos
    Duplicates {
        /// Ruta a analizar (o usar DB si no se especifica)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,

        /// Base de datos
        #[arg(short, long, default_value = "limpiador.db")]
        database: PathBuf,

        /// Guardar resultado en JSON
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Eliminar duplicados automÃ¡ticamente (peligroso!)
        #[arg(long)]
        auto_delete: bool,

        /// TamaÃ±o mÃ­nimo de archivo en MB
        #[arg(long, default_value = "1")]
        min_size_mb: u64,
    },

    /// Buscar imÃ¡genes similares
    SimilarImages {
        /// Ruta a analizar
        #[arg(value_name = "PATH")]
        path: PathBuf,

        /// Umbral de similitud (0.0-1.0)
        #[arg(short, long, default_value = "0.85")]
        threshold: f32,

        /// Guardar resultado en JSON
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Comprimir archivos frÃ­os
    Compress {
        /// Ruta a comprimir
        #[arg(value_name = "PATH")]
        path: PathBuf,

        /// Archivos no abiertos en N dÃ­as
        #[arg(short, long, default_value = "180")]
        age: u32,

        /// Formato (zstd, lz4, brotli)
        #[arg(short, long, default_value = "zstd")]
        format: String,

        /// Nivel de compresiÃ³n (1-22 para zstd)
        #[arg(short, long, default_value = "3")]
        level: i32,

        /// Dry-run (no modificar archivos)
        #[arg(short, long)]
        dry_run: bool,
    },

    /// Limpieza inteligente
    Clean {
        /// Dry-run (no modificar archivos)
        #[arg(short, long)]
        dry_run: bool,

        /// CategorÃ­as a limpiar (separadas por coma)
        #[arg(short, long)]
        categories: Option<String>,

        /// Edad mÃ­nima en dÃ­as
        #[arg(long, default_value = "30")]
        min_age: u32,

        /// LÃ­mite de archivos a procesar
        #[arg(long)]
        limit: Option<usize>,

        /// Guardar reporte en JSON
        #[arg(short, long)]
        output: Option<PathBuf>,
    },

    /// Aplicar reglas automÃ¡ticas
    ApplyRules {
        /// Archivo de reglas (YAML/JSON)
        #[arg(short, long)]
        config: PathBuf,

        /// Dry-run
        #[arg(short, long)]
        dry_run: bool,
    },

    /// Gestionar cuarentena
    Quarantine {
        #[command(subcommand)]
        action: QuarantineAction,
    },

    /// Mostrar estadÃ­sticas
    Stats {
        /// Base de datos
        #[arg(short, long, default_value = "limpiador.db")]
        database: PathBuf,

        /// Mostrar detalles por directorio
        #[arg(long)]
        by_directory: bool,
    },
}

#[derive(Subcommand)]
enum QuarantineAction {
    /// Listar archivos en cuarentena
    List {
        /// Directorio de cuarentena
        #[arg(short, long, default_value = ".limpiador/quarantine")]
        dir: PathBuf,
    },

    /// Restaurar archivo
    Restore {
        /// ID del archivo
        id: String,

        /// Directorio de cuarentena
        #[arg(short, long, default_value = ".limpiador/quarantine")]
        dir: PathBuf,
    },

    /// Purgar archivos antiguos
    Purge {
        /// DÃ­as de antigÃ¼edad
        #[arg(short, long, default_value = "30")]
        days: u32,

        /// Directorio de cuarentena
        #[arg(long, default_value = ".limpiador/quarantine")]
        dir: PathBuf,
    },

    /// Vaciar cuarentena
    Clear {
        /// Directorio de cuarentena
        #[arg(short, long, default_value = ".limpiador/quarantine")]
        dir: PathBuf,

        /// No pedir confirmaciÃ³n
        #[arg(short, long)]
        force: bool,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    color_eyre::install().expect("failed to initialize color-eyre");

    let cli = Cli::parse();

    // Configurar colores
    if cli.no_color {
        colored::control::set_override(false);
    }

    // Configurar logging segÃºn verbosidad
    let log_level = match cli.verbose {
        0 => tracing::Level::WARN,
        1 => tracing::Level::INFO,
        2 => tracing::Level::DEBUG,
        _ => tracing::Level::TRACE,
    };

    tracing_subscriber::fmt()
        .with_max_level(log_level)
        .with_target(false)
        .init();

    // Banner
    print_banner();

    // Ejecutar comando
    let result = match cli.command {
        Commands::Scan {
            path,
            incremental,
            compute_hashes,
            database,
        } => cmd_scan(path, incremental, compute_hashes, database).await,
        Commands::Duplicates {
            path,
            database,
            output,
            auto_delete,
            min_size_mb,
        } => cmd_duplicates(path, database, output, auto_delete, min_size_mb).await,
        Commands::SimilarImages {
            path,
            threshold,
            output,
        } => cmd_similar_images(path, threshold, output).await,
        Commands::Compress {
            path,
            age,
            format,
            level,
            dry_run,
        } => cmd_compress(path, age, format, level, dry_run).await,
        Commands::Clean {
            dry_run,
            categories,
            min_age,
            limit,
            output,
        } => cmd_clean(dry_run, categories, min_age, limit, output).await,
        Commands::ApplyRules { config, dry_run } => cmd_apply_rules(config, dry_run).await,
        Commands::Quarantine { action } => cmd_quarantine(action).await,
        Commands::Stats {
            database,
            by_directory,
        } => cmd_stats(database, by_directory).await,
    };

    if let Err(e) = result {
        eprintln!("{} {}", "âœ— Error:".red().bold(), e);
        std::process::exit(1);
    }

    Ok(())
}

fn print_banner() {
    println!();
    println!(
        "{}",
        "â•”â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•—".cyan()
    );
    println!(
        "{}",
        "â•‘    ðŸ§¹  LIMPIADOR - Disk Cleaner Pro  ðŸ§¹     â•‘"
            .cyan()
            .bold()
    );
    println!(
        "{}",
        "â•‘  La mejor app de limpieza open source      â•‘".cyan()
    );
    println!(
        "{}",
        "â•šâ•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•".cyan()
    );
    println!();
}

async fn cmd_scan(
    path: PathBuf,
    incremental: bool,
    compute_hashes: bool,
    database: PathBuf,
) -> anyhow::Result<()> {
    println!("{} {}", ">> Escaneando:".green().bold(), path.display());

    let start = Instant::now();

    let pb = ProgressBar::new_spinner();
    pb.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.green} {msg}")
            .unwrap(),
    );
    pb.set_message("Escaneando archivos...");

    let scanner = Scanner::new();
    let mut entries = scanner.scan(&path)?;

    pb.finish_and_clear();
    println!(
        "{} {} archivos indexados",
        ">>".green().bold(),
        entries.len()
    );

    if entries.is_empty() {
        println!("{}", "No se encontraron archivos.".yellow());
        return Ok(());
    }

    if compute_hashes {
        println!("{}", "Calculando hashes parciales...".cyan());
        let hash_pb = ProgressBar::new(entries.len() as u64);
        hash_pb.set_style(
            ProgressStyle::default_bar()
                .template("{spinner:.green} {pos}/{len} archivos procesados")
                .unwrap(),
        );
        let hasher = Hasher::new(HashOptions::default());

        for entry in entries.iter_mut() {
            hash_pb.inc(1);
            if !matches!(entry.metadata.file_type, FileType::Regular) {
                continue;
            }

            if let Ok(partial) = hasher.hash_partial(entry.path.as_path()) {
                entry.hash_partial = Some(partial);
            }

            if let Ok(full) = hasher.hash_full(entry.path.as_path()) {
                entry.hash_full = Some(full);
            }
        }

        hash_pb.finish_with_message("Hashes generados");
        println!();
    }

    let mut db = SqliteDatabase::new(&database)?;
    if !incremental {
        println!(
            "{}",
            "Reiniciando base de datos (modo completo)...".yellow()
        );
        db.clear().await?;
    }
    db.insert_files_batch(&entries).await?;

    let total_size: u64 = entries.iter().map(|e| e.metadata.size.0).sum();
    let duration = start.elapsed();

    println!("{}", "Resumen del escaneo:".yellow().bold());
    println!("  Archivos procesados : {}", entries.len());
    println!("  Tamano total        : {}", human_bytes(total_size));
    println!("  Tiempo              : {:.2}s", duration.as_secs_f64());
    println!(
        "  Modo incremental    : {}",
        if incremental { "si" } else { "no" }
    );
    println!("  Base de datos       : {}", database.display());
    println!();

    Ok(())
}

async fn cmd_duplicates(
    path: Option<PathBuf>,
    database: PathBuf,
    output: Option<PathBuf>,
    auto_delete: bool,
    min_size_mb: u64,
) -> anyhow::Result<()> {
    println!("{}", "â†’ Buscando duplicados exactos...".green().bold());
    println!();

    let start = Instant::now();
    let min_size_bytes = min_size_mb * 1024 * 1024;

    // Obtener archivos
    let files = if let Some(scan_path) = path {
        // Escanear nuevo directorio
        println!("Escaneando {}...", scan_path.display());
        let scanner = Scanner::new();
        scanner.scan(&scan_path)?
    } else {
        // Cargar desde DB
        println!("Cargando archivos desde base de datos...");
        let db = SqliteDatabase::new(&database)?;
        let stats = db.stats().await?;
        println!("  Archivos en DB: {}", stats.total_files);

        let files = db.list_all_files().await?;
        if files.is_empty() {
            eprintln!(
                "{}",
                "âš  La base de datos no contiene entradas. Ejecuta un escaneo primero.".yellow()
            );
            return Ok(());
        }

        println!("  Archivos recuperados: {}", files.len());
        files
    };

    // Filtrar por tamaÃ±o mÃ­nimo
    let files: Vec<_> = files
        .into_iter()
        .filter(|f| f.metadata.size.0 >= min_size_bytes)
        .collect();

    println!(
        "Archivos a analizar: {} (>= {} MB)",
        files.len(),
        min_size_mb
    );
    println!();

    // Buscar duplicados
    let pb = ProgressBar::new_spinner();
    pb.set_style(
        ProgressStyle::default_spinner()
            .template("{spinner:.green} {msg}")
            .unwrap(),
    );
    pb.set_message("Detectando duplicados...");

    let finder = ExactDuplicateFinder::new();
    let duplicate_groups = finder.find_duplicates(files).await?;

    pb.finish_and_clear();

    let duration = start.elapsed();

    // Mostrar resultados
    if duplicate_groups.is_empty() {
        println!("{}", "âœ“ No se encontraron duplicados".green().bold());
        return Ok(());
    }

    println!(
        "{} {} grupos de duplicados encontrados",
        "âœ“".green().bold(),
        duplicate_groups.len()
    );
    println!();

    let mut total_wasted = 0u64;
    let mut total_files = 0usize;

    for (i, group) in duplicate_groups.iter().enumerate() {
        total_wasted += group.potential_savings.0;
        total_files += group.files.len();

        if i < 10 {
            // Mostrar solo primeros 10
            println!(
                "{}. Grupo {} - {} archivos - {} desperdiciados",
                i + 1,
                &group.id.to_string()[..8],
                group.files.len(),
                human_bytes(group.potential_savings.0)
            );

            for file in &group.files {
                println!(
                    "   â€¢ {}",
                    file.path.as_path().display().to_string().dimmed()
                );
            }
            println!();
        }
    }

    if duplicate_groups.len() > 10 {
        println!("... y {} grupos mÃ¡s", duplicate_groups.len() - 10);
        println!();
    }

    println!("{}", "â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•".cyan());
    println!(
        "Total archivos duplicados: {}",
        total_files.to_string().yellow()
    );
    println!(
        "Espacio desperdiciado: {}",
        human_bytes(total_wasted).red().bold()
    );
    println!("Tiempo: {:.2}s", duration.as_secs_f64());
    println!("{}", "â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•".cyan());
    println!();

    // Guardar en JSON si se especificÃ³
    if let Some(output_path) = output {
        let json = serde_json::to_string_pretty(&duplicate_groups)?;
        std::fs::write(&output_path, json)?;
        println!("âœ“ Resultados guardados en: {}", output_path.display());
        println!();
    }

    // Auto-delete (peligroso!)
    if auto_delete {
        println!("{}", "âš  MODO AUTO-DELETE ACTIVADO".red().bold());

        let confirm = Confirm::new()
            .with_prompt("Â¿EstÃ¡ SEGURO de que quiere eliminar duplicados automÃ¡ticamente?")
            .default(false)
            .interact()?;

        if !confirm {
            println!("OperaciÃ³n cancelada");
            return Ok(());
        }

        println!();
        println!("Eliminando duplicados (conservando 1 copia de cada)...");

        let pb = ProgressBar::new(duplicate_groups.len() as u64);

        for group in duplicate_groups {
            // Conservar el primero, eliminar el resto
            for file in group.files.iter().skip(1) {
                if let Err(e) = std::fs::remove_file(file.path.as_path()) {
                    eprintln!("Error eliminando {:?}: {}", file.path, e);
                }
            }
            pb.inc(1);
        }

        pb.finish_with_message("âœ“ Duplicados eliminados");
        println!();
        println!("{} liberados", human_bytes(total_wasted).green().bold());
    } else {
        println!(
            "{}",
            "ðŸ’¡ Tip: Use --auto-delete para eliminar duplicados automÃ¡ticamente".dimmed()
        );
        println!(
            "{}",
            "        (Â¡PELIGROSO! AsegÃºrese de tener backups)".dimmed()
        );
    }

    println!();
    Ok(())
}

async fn cmd_similar_images(
    path: PathBuf,
    threshold: f32,
    output: Option<PathBuf>,
) -> anyhow::Result<()> {
    println!(
        "{} {} (umbral: {:.0}%)",
        "â†’ Buscando imÃ¡genes similares en:".green().bold(),
        path.display(),
        threshold * 100.0
    );
    println!();

    let start = Instant::now();

    // Escanear imÃ¡genes
    let pb = ProgressBar::new_spinner();
    pb.set_message("Escaneando imÃ¡genes...");

    let scanner = Scanner::new();
    let all_files = scanner.scan(&path)?;

    // Filtrar solo imÃ¡genes
    let image_extensions = vec!["jpg", "jpeg", "png", "gif", "bmp", "webp"];
    let images: Vec<_> = all_files
        .into_iter()
        .filter(|f| {
            f.path
                .as_path()
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| image_extensions.contains(&e.to_lowercase().as_str()))
                .unwrap_or(false)
        })
        .collect();

    pb.finish_with_message(format!("âœ“ {} imÃ¡genes encontradas", images.len()));

    if images.is_empty() {
        println!("{}", "âš  No se encontraron imÃ¡genes".yellow());
        return Ok(());
    }

    println!();
    println!("Analizando similitud...");

    let pb = ProgressBar::new(images.len() as u64);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{msg} [{bar:40.cyan/blue}] {pos}/{len}")
            .unwrap(),
    );

    let finder = ImageSimilarityFinder::new();
    let similar_groups = finder.find_similar(images, threshold).await?;

    pb.finish_with_message("âœ“ AnÃ¡lisis completado");

    let duration = start.elapsed();

    // Mostrar resultados
    if similar_groups.is_empty() {
        println!();
        println!(
            "{}",
            "âœ“ No se encontraron imÃ¡genes similares".green().bold()
        );
        return Ok(());
    }

    println!();
    println!(
        "{} {} grupos de imÃ¡genes similares",
        "âœ“".green().bold(),
        similar_groups.len()
    );
    println!();

    for (index, group) in similar_groups.iter().enumerate().take(5) {
        let short_id: String = group.id.to_string().chars().take(8).collect();
        let similarity_pct = group.similarity.percentage();

        println!(
            "{}. Grupo {} - {} imagenes - similitud {:.1}%",
            index + 1,
            short_id,
            group.files.len(),
            similarity_pct
        );

        for file in &group.files {
            println!(
                "   �?� {} ({})",
                file.path.as_path().display(),
                human_bytes(file.metadata.size.0)
            );
        }
        println!();
    }

    if similar_groups.len() > 5 {
        println!("... y {} grupos mÃ¡s", similar_groups.len() - 5);
    }

    println!("Tiempo: {:.2}s", duration.as_secs_f64());
    println!();

    // Guardar resultados
    if let Some(output_path) = output {
        let json = serde_json::to_string_pretty(&similar_groups)?;
        std::fs::write(&output_path, json)?;
        println!("âœ“ Resultados guardados en: {}", output_path.display());
    }

    Ok(())
}

async fn cmd_compress(
    path: PathBuf,
    age_days: u32,
    format_str: String,
    level: i32,
    dry_run: bool,
) -> anyhow::Result<()> {
    if dry_run {
        println!(
            "{}",
            "[DRY RUN] No se modificarÃ¡n archivos".yellow().bold()
        );
    }

    println!(
        "{} {}",
        "â†’ Comprimiendo archivos en:".green().bold(),
        path.display()
    );
    println!("  Formato: {} (nivel {})", format_str, level);
    println!("  Edad mÃ­nima: {} dÃ­as", age_days);
    println!();

    // Parsear formato
    let format = match format_str.to_lowercase().as_str() {
        "zstd" => CompressionFormat::Zstd,
        "lz4" => CompressionFormat::Lz4,
        "brotli" => CompressionFormat::Brotli,
        "lzma2" | "7z" => CompressionFormat::Lzma2,
        _ => {
            eprintln!(
                "Formato desconocido: {}. Use: zstd, lz4, brotli, lzma2",
                format_str
            );
            return Ok(());
        }
    };

    let start = Instant::now();

    // Escanear archivos
    let scanner = Scanner::new();
    let files = scanner.scan(&path)?;

    // Filtrar por edad
    let now = chrono::Utc::now().timestamp();
    let cutoff = now - (age_days as i64 * 86400);

    let old_files: Vec<_> = files.into_iter()
        .filter(|f| f.metadata.modified_time.0 < cutoff)
        .filter(|f| f.metadata.size.0 > 1024 * 1024) // > 1MB
        .collect();

    println!("Archivos a comprimir: {}", old_files.len());

    if old_files.is_empty() {
        println!("{}", "âœ“ No hay archivos que comprimir".green());
        return Ok(());
    }

    println!();

    let compressor = create_compressor(format, level);
    let pb = ProgressBar::new(old_files.len() as u64);

    let mut total_original = 0u64;
    let mut total_compressed = 0u64;
    let mut compressed_count = 0;

    for file in old_files {
        if dry_run {
            // Solo estimar
            let ratio = compressor.estimate_ratio(file.path.as_path())?;
            let estimated_size = (file.metadata.size.0 as f32 * ratio) as u64;

            total_original += file.metadata.size.0;
            total_compressed += estimated_size;
            compressed_count += 1;
        } else {
            // Comprimir realmente
            let output = file.path.as_path().with_extension(format!(
                "{}.{}",
                file.path
                    .as_path()
                    .extension()
                    .unwrap_or_default()
                    .to_str()
                    .unwrap_or(""),
                match format {
                    CompressionFormat::Zstd => "zst",
                    CompressionFormat::Lz4 => "lz4",
                    CompressionFormat::Brotli => "br",
                    CompressionFormat::Lzma2 => "7z",
                }
            ));

            match compressor.compress(file.path.as_path(), &output) {
                Ok(result) => {
                    total_original += result.original_size;
                    total_compressed += result.compressed_size;
                    compressed_count += 1;

                    // Eliminar original
                    let _ = std::fs::remove_file(file.path.as_path());
                }
                Err(e) => {
                    eprintln!("Error comprimiendo {:?}: {}", file.path, e);
                }
            }
        }

        pb.inc(1);
    }

    pb.finish_with_message("âœ“ CompresiÃ³n completada");

    let duration = start.elapsed();
    let savings = total_original.saturating_sub(total_compressed);
    let ratio = if total_original > 0 {
        (total_compressed as f64 / total_original as f64) * 100.0
    } else {
        0.0
    };

    println!();
    println!("{}", "â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•".cyan());
    println!("Archivos comprimidos: {}", compressed_count);
    println!("TamaÃ±o original: {}", human_bytes(total_original));
    println!("TamaÃ±o comprimido: {}", human_bytes(total_compressed));
    println!("Ratio: {:.1}%", ratio);
    println!("Ahorrado: {}", human_bytes(savings).green().bold());
    println!("Tiempo: {:.2}s", duration.as_secs_f64());
    println!("{}", "â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•".cyan());
    println!();

    Ok(())
}

async fn cmd_clean(
    dry_run: bool,
    categories_str: Option<String>,
    min_age: u32,
    limit: Option<usize>,
    output: Option<PathBuf>,
) -> anyhow::Result<()> {
    if dry_run {
        println!("{}", "[DRY RUN] No se eliminarÃ¡n archivos".yellow().bold());
    }

    println!(
        "{}",
        "â†’ Ejecutando limpieza inteligente...".green().bold()
    );
    println!();

    let start = Instant::now();

    // Parsear categorÃ­as
    let categories = if let Some(cats) = categories_str {
        cats.split(',')
            .filter_map(|s| match s.trim().to_lowercase().as_str() {
                "browser" | "browsercache" => Some(CleanCategory::BrowserCache),
                "temp" | "tempfiles" => Some(CleanCategory::TempFiles),
                "thumbnails" | "thumbs" => Some(CleanCategory::Thumbnails),
                "logs" | "oldlogs" => Some(CleanCategory::OldLogs),
                "leftovers" | "uninstall" => Some(CleanCategory::UninstallLeftovers),
                "downloads" => Some(CleanCategory::Downloads),
                _ => None,
            })
            .collect()
    } else {
        // Todas las categorÃ­as por defecto
        CleanCategory::all()
    };

    println!("CategorÃ­as a limpiar:");
    for cat in &categories {
        println!("  â€¢ {} - {}", cat.name(), cat.description());
    }
    println!();

    let engine = CleanerEngine::new();

    let options = CleanOptions {
        categories,
        dry_run,
        min_age_days: min_age,
        limit,
        ..Default::default()
    };

    // Encontrar archivos limpiables
    println!("Buscando archivos limpiables...");
    let cleanable = engine.find_cleanable(&options).await?;

    println!("âœ“ {} archivos limpiables encontrados", cleanable.len());

    if cleanable.is_empty() {
        println!("{}", "âœ“ No hay nada que limpiar".green().bold());
        return Ok(());
    }

    println!();

    // Mostrar resumen
    println!("Resumen de limpieza:");
    let total_size: u64 = cleanable.iter().map(|f| f.size).sum();
    println!(
        "  Espacio a liberar: {}",
        human_bytes(total_size).yellow().bold()
    );
    println!();

    // Pedir confirmaciÃ³n si no es dry-run
    if !dry_run {
        let confirm = Confirm::new()
            .with_prompt("Â¿Proceder con la limpieza?")
            .default(false)
            .interact()?;

        if !confirm {
            println!("OperaciÃ³n cancelada");
            return Ok(());
        }
        println!();
    }

    // Ejecutar limpieza
    let pb = ProgressBar::new(cleanable.len() as u64);
    pb.set_style(
        ProgressStyle::default_bar()
            .template("{msg} [{bar:40.cyan/blue}] {pos}/{len}")
            .unwrap(),
    );

    let report = engine.clean(cleanable, &options).await?;

    pb.finish_with_message("âœ“ Limpieza completada");

    let duration = start.elapsed();

    // Mostrar reporte
    println!();
    println!("{}", report.detailed_summary());
    println!();
    println!("Tiempo total: {:.2}s", duration.as_secs_f64());
    println!();

    // Guardar reporte
    if let Some(output_path) = output {
        let json = report.to_json()?;
        std::fs::write(&output_path, json)?;
        println!("âœ“ Reporte guardado en: {}", output_path.display());
    }

    Ok(())
}

async fn cmd_apply_rules(config: PathBuf, dry_run: bool) -> anyhow::Result<()> {
    if dry_run {
        println!("{}", "[DRY RUN] No se aplicarÃ¡n cambios".yellow().bold());
    }

    println!(
        "{} {}",
        "â†’ Aplicando reglas desde:".green().bold(),
        config.display()
    );
    println!();

    // Cargar reglas
    let yaml_content = std::fs::read_to_string(&config)?;
    let mut engine = limpiador_rules::RuleEngine::new();
    engine.load_from_yaml(&yaml_content)?;

    let rules = engine.rules();
    println!("Reglas cargadas: {}", rules.len());

    for rule in rules {
        println!(
            "  â€¢ {} ({})",
            rule.name,
            if rule.enabled { "activa" } else { "inactiva" }
        );
    }

    println!();
    println!(
        "{}",
        "âš  NOTA: EjecuciÃ³n de reglas pendiente de implementaciÃ³n completa".yellow()
    );
    println!("Las reglas se han validado correctamente.");

    Ok(())
}

async fn cmd_quarantine(action: QuarantineAction) -> anyhow::Result<()> {
    match action {
        QuarantineAction::List { dir } => {
            println!(
                "{} {}",
                "â†’ Archivos en cuarentena:".green().bold(),
                dir.display()
            );
            println!();

            let manager = QuarantineManager::new(dir, 30);
            let entries = manager.list_all()?;

            if entries.is_empty() {
                println!("{}", "âœ“ No hay archivos en cuarentena".green());
                return Ok(());
            }

            for entry in entries {
                println!("ID: {}", entry.id);
                println!("  Path original: {}", entry.original_path.display());
                println!("  TamaÃ±o: {}", human_bytes(entry.size));
                println!(
                    "  Fecha: {}",
                    entry.quarantined_at.format("%Y-%m-%d %H:%M:%S")
                );
                println!("  RazÃ³n: {}", entry.reason);
                println!();
            }
        }

        QuarantineAction::Restore { id, dir } => {
            println!(
                "{} {}",
                "â†’ Restaurando desde cuarentena:".green().bold(),
                id
            );

            let uuid = uuid::Uuid::parse_str(&id)?;
            let manager = QuarantineManager::new(dir, 30);

            // Buscar entrada
            let entries = manager.list_all()?;
            let entry = entries
                .into_iter()
                .find(|e| e.id == uuid)
                .ok_or_else(|| anyhow::anyhow!("Archivo no encontrado en cuarentena"))?;

            manager.restore(&entry, true).await?;

            println!(
                "âœ“ Archivo restaurado a: {}",
                entry.original_path.display()
            );
        }

        QuarantineAction::Purge { days, dir } => {
            println!(
                "{} archivos de mÃ¡s de {} dÃ­as",
                "â†’ Purgando".green().bold(),
                days
            );

            let manager = QuarantineManager::new(dir, days);
            let purged = manager.purge_old().await?;

            println!("âœ“ {} archivos purgados", purged.len());
        }

        QuarantineAction::Clear { dir, force } => {
            println!(
                "{} {}",
                "â†’ Vaciando cuarentena:".yellow().bold(),
                dir.display()
            );

            if !force {
                let confirm = Confirm::new()
                    .with_prompt(
                        "Â¿EstÃ¡ seguro de vaciar la cuarentena? Esta acciÃ³n NO se puede deshacer",
                    )
                    .default(false)
                    .interact()?;

                if !confirm {
                    println!("OperaciÃ³n cancelada");
                    return Ok(());
                }
            }

            let manager = QuarantineManager::new(dir.clone(), 0);
            let entries = manager.list_all()?;

            for entry in entries {
                std::fs::remove_file(&entry.quarantine_path)?;
                let metadata_path = dir.join(format!("{}.json", entry.id));
                let _ = std::fs::remove_file(metadata_path);
            }

            println!("âœ“ Cuarentena vaciada");
        }
    }

    Ok(())
}

async fn cmd_stats(database: PathBuf, _by_directory: bool) -> anyhow::Result<()> {
    println!("{}", "== Estadisticas del sistema ==".green().bold());
    println!();

    let db = SqliteDatabase::new(&database)?;
    let stats = db.stats().await?;

    println!("{}", "Base de datos:".yellow().bold());
    println!(
        "  Archivos indexados: {}",
        stats.total_files.to_string().cyan()
    );
    println!("  Tamano total: {}", human_bytes(stats.total_size).cyan());
    println!("  Con hash parcial: {}", stats.files_with_partial_hash);
    println!("  Con hash completo: {}", stats.files_with_full_hash);
    println!(
        "  Tamano de la DB: {}",
        human_bytes(stats.database_size_bytes)
    );
    println!();

    let mut sys = System::new_all();
    sys.refresh_all();

    println!("{}", "Sistema:".yellow().bold());
    println!("  CPU logicas: {}", sys.cpus().len().to_string().cyan());
    println!("  RAM total: {}", human_bytes(sys.total_memory() * 1024));
    println!(
        "  RAM disponible: {}",
        human_bytes(sys.available_memory() * 1024)
    );
    println!();

    let disks = Disks::new_with_refreshed_list();

    for disk in disks.list() {
        let total = disk.total_space();
        let available = disk.available_space();
        let used = total.saturating_sub(available);
        let used_percent = if total > 0 {
            (used as f64 / total as f64) * 100.0
        } else {
            0.0
        };

        println!(
            "  Disco: {} ({})",
            disk.name().to_string_lossy(),
            disk.mount_point().display()
        );
        println!("    Total: {}", human_bytes(total));
        println!("    Usado: {} ({:.1}%)", human_bytes(used), used_percent);
        println!("    Disponible: {}", human_bytes(available).green());
        println!();
    }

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
