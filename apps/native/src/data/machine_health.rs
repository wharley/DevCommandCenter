//! A machine's health as its DCC reads it (`/api/v1/machine/health`):
//! processor, memory, the home's disk, how pressed they are, and the memory
//! each task's processes use; and "Parar", which ends a task's processes.
//! Asked of this computer's DCC, or of a machine's through `on_machine`.

use serde::Deserialize;
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};
use crate::i18n::{say, say_with};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    #[default]
    None,
    Elevated,
    Severe,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskUse {
    pub workspace_id: String,
    pub session_id: Option<String>,
    pub title: String,
    pub project: String,
    pub running: bool,
    pub memory_bytes: u64,
    pub heaviest: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MachineHealth {
    pub cpu_percent: Option<f64>,
    pub cores: usize,
    pub memory_used: u64,
    pub memory_total: u64,
    pub disk_free: u64,
    pub disk_total: u64,
    pub memory_level: Level,
    pub disk_level: Level,
    pub uptime_secs: u64,
    /// What DCC and its agents hold; `None` from an older DCC.
    pub dcc_bytes: Option<u64>,
    /// Bytes a Mac wrote to swap since it started.
    pub swapped_out: Option<u64>,
    pub tasks: Vec<TaskUse>,
}

impl MachineHealth {
    /// "41" of "memória 41%".
    pub fn memory_percent(&self) -> Option<u64> {
        (self.memory_total > 0)
            .then(|| (self.memory_used as f64 * 100.0 / self.memory_total as f64).round() as u64)
    }

    /// Whether DCC holds enough of the memory (a fifth) for stopping a task to
    /// help. An older DCC does not say: it is taken as so.
    pub fn dcc_weighs(&self) -> bool {
        self.dcc_bytes
            .is_none_or(|bytes| bytes.saturating_mul(5) >= self.memory_total)
    }

    /// Who holds the memory and what helps, under a memory warning.
    pub fn memory_advice(&self) -> String {
        let Some(bytes) = self.dcc_bytes else {
            return say("machines.health.memoryUnknown");
        };
        let key = match (self.dcc_weighs(), self.tasks.is_empty()) {
            (false, _) => "machines.health.memoryOthers",
            (true, false) => "machines.health.memoryTasks",
            (true, true) => "machines.health.memoryDcc",
        };
        say_with(
            key,
            &[("used", &size(bytes)), ("total", &size(self.memory_total))],
        )
    }

    /// How many tasks have an agent at work.
    pub fn running(&self) -> usize {
        self.tasks.iter().filter(|task| task.running).count()
    }
}

/// "6,6 GB", "512 MB": bytes the way the page reads them.
pub fn size(bytes: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let gb = bytes as f64 / GB;
    if gb >= 100.0 {
        format!("{gb:.0} GB")
    } else if gb >= 1.0 {
        format!("{gb:.1} GB").replace('.', ",")
    } else {
        format!("{:.0} MB", bytes as f64 / 1024.0 / 1024.0)
    }
}

impl DesktopApi {
    /// This API's machine's health.
    pub fn machine_health(&self) -> Result<MachineHealth, ApiError> {
        let value = self.get("/api/v1/machine/health")?;
        serde_json::from_value(value).map_err(|error| ApiError::Failed(error.to_string()))
    }

    /// Ends a task's processes on this API's machine; answers how many.
    pub fn stop_task_processes(&self, workspace_id: &str) -> Result<u64, ApiError> {
        let value = self.post(
            "/api/v1/machine/health/stop",
            &json!({ "workspaceId": workspace_id }),
        )?;
        Ok(value.get("stopped").and_then(|v| v.as_u64()).unwrap_or(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_like_the_mockup() {
        assert_eq!(size(6_600 * 1024 * 1024 + 50 * 1024 * 1024), "6,5 GB");
        assert_eq!(size(193 * 1024 * 1024 * 1024), "193 GB");
        assert_eq!(size(512 * 1024 * 1024), "512 MB");
    }

    #[test]
    fn the_advice_says_whose_memory_it_is() {
        const GB: u64 = 1024 * 1024 * 1024;
        let mut health = MachineHealth {
            memory_total: 8 * GB,
            dcc_bytes: Some(GB / 2),
            ..Default::default()
        };
        assert!(!health.dcc_weighs());
        assert!(health.memory_advice().contains("outros programas"));
        health.dcc_bytes = Some(2 * GB);
        assert!(health.dcc_weighs());
        assert!(!health.memory_advice().contains("Parar"));
        health.tasks = vec![TaskUse::default()];
        assert_eq!(
            health.memory_advice(),
            "O DCC e os agentes usam 2,0 GB de 8,0 GB. Parar a tarefa maior ajuda."
        );
        // An older DCC does not measure itself.
        health.dcc_bytes = None;
        assert!(health.dcc_weighs());
    }

    #[test]
    fn a_health_answer_reads_with_its_tasks() {
        let health: MachineHealth = serde_json::from_value(json!({
            "cpuPercent": 18.0, "cores": 4, "memoryUsed": 41, "memoryTotal": 100,
            "diskFree": 1, "diskTotal": 2, "memoryLevel": "elevated", "diskLevel": "none",
            "uptimeSecs": 3, "tasks": [{ "workspaceId": "w", "title": "SMS", "running": true,
            "memoryBytes": 5, "heaviest": "cargo test" }]
        }))
        .unwrap();
        assert_eq!(health.memory_percent(), Some(41));
        assert_eq!(health.memory_level, Level::Elevated);
        assert_eq!(health.running(), 1);
        assert_eq!(health.tasks[0].heaviest, "cargo test");
    }
}
