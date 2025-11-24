/*!
# Limpiador Pro

Funcionalidades profesionales avanzadas para optimización y mantenimiento del sistema.

## Módulos

### Fragmentación
Análisis de fragmentación de archivos y sugerencias de desfragmentación.

```rust
use limpiador_pro::fragmentation::FragmentationAnalyzer;

let analyzer = FragmentationAnalyzer::new(2);
let report = analyzer.analyze_files(&files)?;
println!("Archivos fragmentados: {}", report.fragmented_files.len());
```

### Programación de Tareas
Sistema de scheduler para automatización de limpieza.

```rust
use limpiador_pro::scheduler::{TaskScheduler, ScheduledTask, Schedule};

let mut scheduler = TaskScheduler::new();
let task = ScheduledTask::new(
    "daily_cleanup",
    Schedule::Daily { hour: 3, minute: 0 },
    TaskAction::CleanCategories { categories: vec!["temp_files".to_string()], dry_run: false },
);
scheduler.add_task(task);
```

### Comparación de Carpetas
Comparación avanzada de directorios con sugerencias de sincronización.

```rust
use limpiador_pro::folder_compare::{FolderComparator, ComparisonMode};

let comparator = FolderComparator::new(ComparisonMode::Content);
let result = comparator.compare(left_path, right_path)?;
println!("Diferencias encontradas: {}", result.summary.different);
```

### Análisis de Enlaces
Detección y análisis de enlaces simbólicos y hardlinks.

```rust
use limpiador_pro::links::LinksAnalyzer;

let analyzer = LinksAnalyzer::new();
let report = analyzer.analyze_files(&files)?;
println!("Enlaces rotos: {}", report.broken_links.len());
```
*/

pub mod folder_compare;
pub mod fragmentation;
pub mod links;
pub mod scheduler;

pub use folder_compare::{
    ComparisonMode, ComparisonSummary, FolderComparator, FolderComparisonResult, SyncDirection,
};
pub use fragmentation::{FragmentationAnalyzer, FragmentationInfo, FragmentationReport};
pub use links::{HardlinkGroup, LinkInfo, LinkType, LinksAnalyzer, LinksReport, SymlinkChain};
pub use scheduler::{
    Schedule, ScheduledTask, TaskAction, TaskExecution, TaskScheduler, TaskTemplates, Weekday,
};
