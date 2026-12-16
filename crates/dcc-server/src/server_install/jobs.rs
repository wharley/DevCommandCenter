//! Adding a server runs in the background while the screen asks how it
//! goes (the steps card): one job per server added, kept in memory until
//! the app leaves. A job installs and then pairs; when pairing fails after
//! a good install, "Conectar de novo" pairs again without installing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use serde::Serialize;

use super::install::{self, Event, InstallError, Step};
use super::pair;
use super::ssh::{Auth, Target};
use crate::machines::MachineRegistry;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepView {
    /// `probe`, `user`, `engine`, `service`, `pair`.
    pub step: &'static str,
    /// `running`, `done`, `failed`.
    pub state: &'static str,
    pub detail: Option<String>,
    pub seconds: Option<u64>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProblemView {
    pub blocking: bool,
    pub what: String,
    pub fix: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum Outcome {
    Running,
    /// Installed and paired: the machine is in the list.
    #[serde(rename_all = "camelCase")]
    Ready {
        machine_id: String,
        version: String,
    },
    /// Installed, but this Mac could not pair: trying again only pairs.
    #[serde(rename_all = "camelCase")]
    Installed {
        reason: String,
    },
    #[serde(rename_all = "camelCase")]
    Failed {
        reason: String,
        /// Whether anything on the machine changed ("Nada foi mudado").
        changed: bool,
        details: String,
        problems: Vec<ProblemView>,
    },
    Stopped,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub id: String,
    pub name: String,
    /// `root@189.24.2.232`.
    pub address: String,
    pub steps: Vec<StepView>,
    pub outcome: Outcome,
}

struct Job {
    view: JobView,
    started: Option<Instant>,
    /// Where DCC runs on the machine, once installed.
    service: Option<Target>,
    task: Option<tokio::task::AbortHandle>,
}

fn jobs() -> &'static Mutex<HashMap<String, Job>> {
    static JOBS: OnceLock<Mutex<HashMap<String, Job>>> = OnceLock::new();
    JOBS.get_or_init(Default::default)
}

fn with_job(id: &str, change: impl FnOnce(&mut Job)) {
    if let Some(job) = jobs().lock().unwrap_or_else(|e| e.into_inner()).get_mut(id) {
        change(job);
    }
}

fn step_name(step: Step) -> &'static str {
    match step {
        Step::Probe => "probe",
        Step::User => "user",
        Step::Engine => "engine",
        Step::Service => "service",
    }
}

fn started(id: &str, step: &'static str) {
    with_job(id, |job| {
        job.started = Some(Instant::now());
        job.view.steps.push(StepView {
            step,
            state: "running",
            detail: None,
            seconds: None,
        });
    });
}

fn finished(id: &str, state: &'static str, detail: Option<String>) {
    with_job(id, |job| {
        let seconds = job.started.map(|at| at.elapsed().as_secs().max(1));
        if let Some(last) = job.view.steps.last_mut() {
            last.state = state;
            if detail.is_some() {
                last.detail = detail;
            }
            last.seconds = seconds;
        }
    });
}

fn outcome(id: &str, outcome: Outcome) {
    with_job(id, |job| job.view.outcome = outcome);
}

/// What a stop means on the card.
fn failure(error: &InstallError) -> Outcome {
    let (reason, details, problems) = match error {
        InstallError::Ssh(_, error) => (error.to_string(), String::new(), Vec::new()),
        InstallError::Blocked(problems) => (
            "a máquina não tem o que o DCC precisa".to_string(),
            String::new(),
            problems
                .iter()
                .map(|problem| ProblemView {
                    blocking: problem.blocking,
                    what: problem.what.clone(),
                    fix: problem.fix.clone(),
                })
                .collect(),
        ),
        InstallError::Step {
            reason, details, ..
        } => (reason.clone(), details.clone(), Vec::new()),
    };
    Outcome::Failed {
        reason,
        changed: error.changed(),
        details,
        problems,
    }
}

/// Starts adding `target`; the job's id to ask about it.
pub fn start(
    registry: Arc<MachineRegistry>,
    dir: PathBuf,
    target: Target,
    auth: Auth,
    name: String,
    version: String,
) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let view = JobView {
        id: id.clone(),
        name: name.clone(),
        address: format!("{}@{}", target.user, target.host),
        steps: Vec::new(),
        outcome: Outcome::Running,
    };
    jobs().lock().unwrap_or_else(|e| e.into_inner()).insert(
        id.clone(),
        Job {
            view,
            started: None,
            service: None,
            task: None,
        },
    );
    let job = id.clone();
    let task =
        tokio::spawn(async move {
            let zone = install::local_time_zone();
            let installed =
                install::install(&dir, &target, &auth, &version, zone.as_deref(), |event| {
                    match event {
                        Event::Started(step) => started(&job, step_name(step)),
                        Event::Done(_, detail) => finished(&job, "done", detail),
                    }
                })
                .await;
            match installed {
                Ok(installed) => {
                    with_job(&job, |entry| entry.service = Some(installed.target.clone()));
                    pair_step(
                        &job,
                        &registry,
                        &dir,
                        &installed.target,
                        name,
                        installed.version,
                    )
                    .await;
                }
                Err(error) => {
                    finished(&job, "failed", None);
                    outcome(&job, failure(&error));
                }
            }
        });
    with_job(&id, |job| job.task = Some(task.abort_handle()));
    id
}

async fn pair_step(
    job: &str,
    registry: &MachineRegistry,
    dir: &std::path::Path,
    service: &Target,
    name: String,
    version: String,
) {
    started(job, "pair");
    match pair::pair(dir, service, registry, Some(name)).await {
        Ok(machine) => {
            // Its ports (and later its API) go this way too.
            let _ = crate::machine_ssh::save(
                dir,
                &machine.id,
                crate::machine_ssh::SshRoute::of(service),
            );
            finished(job, "done", None);
            outcome(
                job,
                Outcome::Ready {
                    machine_id: machine.id,
                    version,
                },
            );
        }
        Err(error) => {
            finished(job, "failed", Some(error.to_string()));
            outcome(
                job,
                Outcome::Installed {
                    reason: error.to_string(),
                },
            );
        }
    }
}

/// Pairs again a machine whose install went well ("Conectar de novo").
pub fn retry_pair(registry: Arc<MachineRegistry>, dir: PathBuf, id: &str) -> bool {
    let found = jobs()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .and_then(|job| {
            job.service
                .clone()
                .map(|target| (target, job.view.name.clone()))
        });
    let Some((target, name)) = found else {
        return false;
    };
    outcome(id, Outcome::Running);
    let job = id.to_string();
    let task = tokio::spawn(async move {
        pair_step(&job, &registry, &dir, &target, name, String::new()).await;
    });
    with_job(id, |entry| entry.task = Some(task.abort_handle()));
    true
}

/// Stops a job between its steps' commands ("Parar").
pub fn stop(id: &str) -> bool {
    let mut found = false;
    with_job(id, |job| {
        if let Some(task) = job.task.take() {
            task.abort();
        }
        if matches!(job.view.outcome, Outcome::Running) {
            if let Some(last) = job
                .view
                .steps
                .last_mut()
                .filter(|step| step.state == "running")
            {
                last.state = "failed";
            }
            job.view.outcome = Outcome::Stopped;
        }
        found = true;
    });
    found
}

pub fn view(id: &str) -> Option<JobView> {
    jobs()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .map(|job| job.view.clone())
}

/// The jobs still running, for "Adicionando … · ver os passos".
pub fn running() -> Vec<JobView> {
    jobs()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .filter(|job| matches!(job.view.outcome, Outcome::Running))
        .map(|job| job.view.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::probe::Problem;
    use super::super::ssh::SshError;
    use super::*;

    #[test]
    fn a_stop_says_why_and_whether_the_machine_changed() {
        let blocked = failure(&InstallError::Blocked(vec![Problem {
            blocking: true,
            what: "sem git".into(),
            fix: "apt install git".into(),
        }]));
        let Outcome::Failed {
            changed, problems, ..
        } = blocked
        else {
            panic!()
        };
        assert!(!changed);
        assert_eq!(problems[0].fix, "apt install git");
        let denied = failure(&InstallError::Ssh(Step::Probe, SshError::Denied));
        assert!(matches!(denied, Outcome::Failed { changed: false, .. }));
        let json = serde_json::to_value(Outcome::Ready {
            machine_id: "m".into(),
            version: "0.3.24".into(),
        })
        .unwrap();
        assert_eq!(json["state"], "ready");
        assert_eq!(json["machineId"], "m");
    }

    #[test]
    fn steps_are_timed_and_end_with_their_state() {
        let id = "job-test".to_string();
        jobs().lock().unwrap().insert(
            id.clone(),
            Job {
                view: JobView {
                    id: id.clone(),
                    name: "VPS".into(),
                    address: "root@h".into(),
                    steps: Vec::new(),
                    outcome: Outcome::Running,
                },
                started: None,
                service: None,
                task: None,
            },
        );
        started(&id, "probe");
        finished(&id, "done", Some("Ubuntu".into()));
        started(&id, "user");
        assert!(running().iter().any(|job| job.id == id));
        assert!(stop(&id));
        let job = view(&id).unwrap();
        assert_eq!(job.steps[0].state, "done");
        assert_eq!(job.steps[0].seconds, Some(1));
        assert_eq!(job.steps[1].state, "failed");
        assert!(matches!(job.outcome, Outcome::Stopped));
    }
}
