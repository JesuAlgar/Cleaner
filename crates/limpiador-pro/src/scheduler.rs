/*!
# Task Scheduler

Sistema de programación de tareas automáticas para limpieza programada.

## Características

- Programación basada en cron expressions
- Tareas recurrentes (diaria, semanal, mensual)
- Ejecución en segundo plano
- Historial de ejecuciones
- Notificaciones de resultados

## Ejemplos

```rust
use limpiador_pro::scheduler::{TaskScheduler, ScheduledTask, Schedule};

let mut scheduler = TaskScheduler::new();

// Limpieza diaria a las 3 AM
let task = ScheduledTask::new(
    "daily_cleanup",
    Schedule::Cron("0 3 * * *".to_string()),
    TaskAction::CleanCategories(vec![CleanCategory::TempFiles]),
);

scheduler.add_task(task);
```
*/

use chrono::{DateTime, Datelike, Duration, Utc};
use cron::Schedule as CronSchedule;
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use tracing::{debug, info, warn};
use uuid::Uuid;

/// Programación de una tarea
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Schedule {
    /// Expresión cron (ej: "0 3 * * *" = 3 AM diario)
    Cron(String),

    /// Intervalo fijo en minutos
    Interval { minutes: u64 },

    /// Una sola vez en fecha específica
    Once(DateTime<Utc>),

    /// Diario a una hora específica
    Daily { hour: u32, minute: u32 },

    /// Semanal en día específico
    Weekly {
        day: Weekday,
        hour: u32,
        minute: u32,
    },

    /// Mensual en día específico
    Monthly { day: u32, hour: u32, minute: u32 },
}

/// Día de la semana
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Weekday {
    Monday,
    Tuesday,
    Wednesday,
    Thursday,
    Friday,
    Saturday,
    Sunday,
}

impl Weekday {
    fn to_cron_day(&self) -> u32 {
        match self {
            Self::Sunday => 0,
            Self::Monday => 1,
            Self::Tuesday => 2,
            Self::Wednesday => 3,
            Self::Thursday => 4,
            Self::Friday => 5,
            Self::Saturday => 6,
        }
    }
}

/// Acción a ejecutar cuando se dispara la tarea
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskAction {
    /// Limpiar categorías específicas
    CleanCategories {
        categories: Vec<String>,
        dry_run: bool,
    },

    /// Buscar duplicados
    FindDuplicates { paths: Vec<String> },

    /// Comprimir archivos antiguos
    CompressOldFiles { min_days_old: u32, min_size_mb: u64 },

    /// Archivar archivos sin uso
    ArchiveUnusedFiles {
        days_threshold: u32,
        destination: String,
    },

    /// Generar reporte de análisis
    GenerateReport,

    /// Comando personalizado
    Custom { command: String, args: Vec<String> },
}

/// Tarea programada
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledTask {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub schedule: Schedule,
    pub action: TaskAction,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
    pub last_run: Option<DateTime<Utc>>,
    pub next_run: Option<DateTime<Utc>>,
    pub run_count: u64,
}

impl ScheduledTask {
    pub fn new(name: impl Into<String>, schedule: Schedule, action: TaskAction) -> Self {
        let mut task = Self {
            id: Uuid::new_v4(),
            name: name.into(),
            description: None,
            schedule,
            action,
            enabled: true,
            created_at: Utc::now(),
            last_run: None,
            next_run: None,
            run_count: 0,
        };

        // Calcular próxima ejecución
        task.next_run = task.calculate_next_run();
        task
    }

    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Calcula la próxima fecha de ejecución
    pub fn calculate_next_run(&self) -> Option<DateTime<Utc>> {
        let now = Utc::now();

        match &self.schedule {
            Schedule::Cron(expr) => {
                if let Ok(schedule) = CronSchedule::from_str(expr) {
                    schedule.upcoming(Utc).next()
                } else {
                    warn!("Expresión cron inválida: {}", expr);
                    None
                }
            }

            Schedule::Interval { minutes } => Some(now + Duration::minutes(*minutes as i64)),

            Schedule::Once(dt) => {
                if *dt > now {
                    Some(*dt)
                } else {
                    None // Ya pasó
                }
            }

            Schedule::Daily { hour, minute } => {
                let mut next = now.date_naive().and_hms_opt(*hour, *minute, 0)?.and_utc();

                if next <= now {
                    next = next + Duration::days(1);
                }

                Some(next)
            }

            Schedule::Weekly { day, hour, minute } => {
                let target_day = day.to_cron_day();
                let current_day = now.weekday().num_days_from_sunday();

                let mut days_until = (target_day as i64 - current_day as i64 + 7) % 7;
                if days_until == 0 {
                    // Es hoy, verificar si ya pasó la hora
                    let today_time = now.date_naive().and_hms_opt(*hour, *minute, 0)?.and_utc();

                    if today_time <= now {
                        days_until = 7; // Siguiente semana
                    }
                }

                let next = now.date_naive().and_hms_opt(*hour, *minute, 0)?.and_utc()
                    + Duration::days(days_until);

                Some(next)
            }

            Schedule::Monthly { day, hour, minute } => {
                let mut year = now.year();
                let mut month = now.month();

                let mut next = chrono::NaiveDate::from_ymd_opt(year, month, *day)
                    .and_then(|d| d.and_hms_opt(*hour, *minute, 0))
                    .map(|dt| dt.and_utc());

                if next.is_none() || next.unwrap() <= now {
                    // Siguiente mes
                    month += 1;
                    if month > 12 {
                        month = 1;
                        year += 1;
                    }

                    next = chrono::NaiveDate::from_ymd_opt(year, month, *day)
                        .and_then(|d| d.and_hms_opt(*hour, *minute, 0))
                        .map(|dt| dt.and_utc());
                }

                next
            }
        }
    }

    /// Marca la tarea como ejecutada
    pub fn mark_executed(&mut self) {
        self.last_run = Some(Utc::now());
        self.run_count += 1;
        self.next_run = self.calculate_next_run();
    }

    /// Verifica si la tarea debe ejecutarse ahora
    pub fn should_run_now(&self) -> bool {
        if !self.enabled {
            return false;
        }

        if let Some(next_run) = self.next_run {
            Utc::now() >= next_run
        } else {
            false
        }
    }
}

/// Resultado de ejecución de tarea
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskExecution {
    pub task_id: Uuid,
    pub task_name: String,
    pub started_at: DateTime<Utc>,
    pub completed_at: Option<DateTime<Utc>>,
    pub success: bool,
    pub error_message: Option<String>,
    pub details: serde_json::Value,
}

/// Scheduler de tareas
pub struct TaskScheduler {
    tasks: Vec<ScheduledTask>,
    execution_history: Vec<TaskExecution>,
    max_history_size: usize,
}

impl TaskScheduler {
    pub fn new() -> Self {
        Self {
            tasks: Vec::new(),
            execution_history: Vec::new(),
            max_history_size: 1000,
        }
    }

    /// Agrega una tarea al scheduler
    pub fn add_task(&mut self, task: ScheduledTask) {
        info!("Agregando tarea: {} ({})", task.name, task.id);
        self.tasks.push(task);
    }

    /// Elimina una tarea
    pub fn remove_task(&mut self, task_id: &Uuid) -> bool {
        if let Some(pos) = self.tasks.iter().position(|t| t.id == *task_id) {
            let task = self.tasks.remove(pos);
            info!("Tarea eliminada: {} ({})", task.name, task.id);
            true
        } else {
            false
        }
    }

    /// Habilita/deshabilita una tarea
    pub fn set_task_enabled(&mut self, task_id: &Uuid, enabled: bool) -> bool {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == *task_id) {
            task.enabled = enabled;
            info!(
                "Tarea {} {}",
                task.name,
                if enabled {
                    "habilitada"
                } else {
                    "deshabilitada"
                }
            );
            true
        } else {
            false
        }
    }

    /// Obtiene todas las tareas
    pub fn get_tasks(&self) -> &[ScheduledTask] {
        &self.tasks
    }

    /// Obtiene tareas que deben ejecutarse ahora
    pub fn get_pending_tasks(&mut self) -> Vec<&mut ScheduledTask> {
        self.tasks
            .iter_mut()
            .filter(|t| t.should_run_now())
            .collect()
    }

    /// Registra una ejecución en el historial
    pub fn record_execution(&mut self, execution: TaskExecution) {
        self.execution_history.push(execution);

        // Limitar tamaño del historial
        if self.execution_history.len() > self.max_history_size {
            self.execution_history.drain(0..100); // Eliminar las 100 más antiguas
        }
    }

    /// Obtiene el historial de ejecuciones
    pub fn get_execution_history(&self) -> &[TaskExecution] {
        &self.execution_history
    }

    /// Obtiene el historial de una tarea específica
    pub fn get_task_history(&self, task_id: &Uuid) -> Vec<&TaskExecution> {
        self.execution_history
            .iter()
            .filter(|e| e.task_id == *task_id)
            .collect()
    }

    /// Actualiza todas las tareas (recalcula next_run)
    pub fn update_all_tasks(&mut self) {
        for task in &mut self.tasks {
            if task.enabled {
                task.next_run = task.calculate_next_run();
            }
        }
    }

    /// Exporta configuración de tareas
    pub fn export_config(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.tasks)
    }

    /// Importa configuración de tareas
    pub fn import_config(&mut self, json: &str) -> Result<(), serde_json::Error> {
        let tasks: Vec<ScheduledTask> = serde_json::from_str(json)?;
        self.tasks = tasks;
        Ok(())
    }
}

impl Default for TaskScheduler {
    fn default() -> Self {
        Self::new()
    }
}

/// Plantillas de tareas comunes
pub struct TaskTemplates;

impl TaskTemplates {
    /// Limpieza diaria de temporales a las 3 AM
    pub fn daily_temp_cleanup() -> ScheduledTask {
        ScheduledTask::new(
            "Daily Temp Cleanup",
            Schedule::Daily { hour: 3, minute: 0 },
            TaskAction::CleanCategories {
                categories: vec!["temp_files".to_string(), "browser_cache".to_string()],
                dry_run: false,
            },
        )
        .with_description("Limpieza diaria de archivos temporales")
    }

    /// Búsqueda semanal de duplicados los domingos
    pub fn weekly_duplicate_scan() -> ScheduledTask {
        ScheduledTask::new(
            "Weekly Duplicate Scan",
            Schedule::Weekly {
                day: Weekday::Sunday,
                hour: 2,
                minute: 0,
            },
            TaskAction::FindDuplicates {
                paths: vec!["C:\\Users".to_string()],
            },
        )
        .with_description("Búsqueda semanal de archivos duplicados")
    }

    /// Compresión mensual de archivos antiguos
    pub fn monthly_compression() -> ScheduledTask {
        ScheduledTask::new(
            "Monthly Compression",
            Schedule::Monthly {
                day: 1,
                hour: 4,
                minute: 0,
            },
            TaskAction::CompressOldFiles {
                min_days_old: 90,
                min_size_mb: 10,
            },
        )
        .with_description("Compresión mensual de archivos antiguos")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_schedule_creation() {
        let task = ScheduledTask::new(
            "test_task",
            Schedule::Daily {
                hour: 10,
                minute: 30,
            },
            TaskAction::GenerateReport,
        );

        assert_eq!(task.name, "test_task");
        assert!(task.enabled);
        assert_eq!(task.run_count, 0);
    }

    #[test]
    fn test_next_run_calculation() {
        let task = ScheduledTask::new(
            "test",
            Schedule::Interval { minutes: 60 },
            TaskAction::GenerateReport,
        );

        assert!(task.next_run.is_some());
        assert!(task.next_run.unwrap() > Utc::now());
    }

    #[test]
    fn test_scheduler_operations() {
        let mut scheduler = TaskScheduler::new();

        let task = ScheduledTask::new(
            "test",
            Schedule::Daily {
                hour: 10,
                minute: 0,
            },
            TaskAction::GenerateReport,
        );

        let task_id = task.id;
        scheduler.add_task(task);

        assert_eq!(scheduler.get_tasks().len(), 1);

        scheduler.set_task_enabled(&task_id, false);
        assert!(!scheduler.get_tasks()[0].enabled);

        scheduler.remove_task(&task_id);
        assert_eq!(scheduler.get_tasks().len(), 0);
    }
}
