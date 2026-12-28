//! "Preparar a máquina" (`docs/mockups/provedores-preparar-maquina.html`,
//! screen 2, local): what this machine does on its own once the paired
//! desktop asks, so the person repeats nothing by hand. Each agent CLI is
//! installed by this server itself with its maker's installer, into the
//! home of this machine's user, without sudo, one after another (never
//! typed in a shell the person watches); the desktop's git name and e-mail
//! become this machine's when it has none. The state of each step is kept
//! here and read back by the desktop while it runs.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::code_programs::{self, ProgramsStep};
use crate::machine_audio::{self, AudioStep};
use crate::machine_browser::{self, BrowserStep};
use crate::machine_browser_install;

/// How long one installer may run before it counts as failed.
const INSTALL_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// How much of a failed installer's output the desktop shows.
const TAIL: usize = 600;

/// Node for agents only `npm` installs (Gemini): the current LTS line from
/// nodejs.org, checked against its own SHA-256 list, unpacked under
/// `~/.dcc/tools`, with `node`, `npm` and `npx` linked into `~/.local/bin`.
const NODE_BOOTSTRAP: &str = r#"set -euo pipefail
if command -v npm >/dev/null 2>&1; then exit 0; fi
case "$(uname -m)" in
  x86_64|amd64) arch=x64 ;;
  aarch64|arm64) arch=arm64 ;;
  *) echo "Arquitetura sem Node oficial: $(uname -m)"; exit 1 ;;
esac
case "$(uname -s)" in
  Linux) os=linux ;;
  Darwin) os=darwin ;;
  *) echo "Sistema sem Node oficial: $(uname -s)"; exit 1 ;;
esac
base=https://nodejs.org/dist/latest-v22.x
dir="$HOME/.dcc/tools"
mkdir -p "$dir" "$HOME/.local/bin"
sums="$(curl -fsSL "$base/SHASUMS256.txt")"
line="$(printf '%s\n' "$sums" | grep -E " node-v[0-9.]+-$os-$arch\.tar\.gz$" | head -n1)"
[ -n "$line" ] || { echo "Node para $os-$arch não encontrado em $base"; exit 1; }
sum="${line%% *}"; file="${line##* }"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
curl -fsSL "$base/$file" -o "$tmp/$file"
echo "$sum  $tmp/$file" | sha256sum -c - >/dev/null 2>&1 \
  || echo "$sum  $tmp/$file" | shasum -a 256 -c - >/dev/null
tar -xzf "$tmp/$file" -C "$dir"
home="$dir/${file%.tar.gz}"
for bin in node npm npx; do ln -sf "$home/bin/$bin" "$HOME/.local/bin/$bin"; done
"#;

/// The installer of each agent DCC installs, as its maker publishes it.
/// Antigravity is not here: its verified runtime comes from DCC's own
/// installer (`install_antigravity_for_state`).
pub fn installer(provider_id: &str) -> Option<String> {
    Some(match provider_id {
        "claude_code" => "curl -fsSL https://claude.ai/install.sh | bash".into(),
        "codex" => "curl -fsSL https://chatgpt.com/codex/install.sh | sh".into(),
        "cursor" => "curl https://cursor.com/install -fsS | bash".into(),
        "grok" => "curl -fsSL https://x.ai/cli/unified/install.sh | bash".into(),
        "droid" => "curl -fsSL https://app.factory.ai/cli | sh".into(),
        // Gemini ships through npm only: Node first when the machine has none.
        "gemini" => {
            format!("{NODE_BOOTSTRAP}\nnpm install -g --prefix \"$HOME/.local\" @google/gemini-cli")
        }
        _ => return None,
    })
}

/// Whether DCC knows how to install this agent here.
pub fn installable(provider_id: &str) -> bool {
    provider_id == "antigravity" || installer(provider_id).is_some()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum Step {
    Waiting,
    Installing,
    Installed,
    Failed { message: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum GitStep {
    /// Set from the desktop's.
    Copied {
        name: String,
        email: String,
    },
    /// The machine had its own: left as it is.
    Kept {
        name: String,
        email: String,
    },
    Failed {
        message: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Agent id → its step, for every agent asked so far.
    pub agents: BTreeMap<String, Step>,
    pub git: Option<GitStep>,
    /// "Programas do GitHub e do GitLab" (`code_programs`).
    pub programs: Option<ProgramsStep>,
    /// Understanding an attached audio (`machine_audio`); `None` where this
    /// machine's engine cannot.
    pub audio: Option<AudioStep>,
    /// The machine's own browser and its sandbox (`machine_browser`);
    /// `None` off Linux.
    pub browser: Option<BrowserStep>,
}

/// What the queue installs next: what signs in to the code first, small and
/// awaited by the person; the agents, and the audio after them.
enum Job {
    Programs,
    Agent(String),
    Audio,
    Browser,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct GitIdentity {
    pub name: String,
    pub email: String,
    /// "Mudar" in the sheet: these replace what the machine has.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    #[serde(default)]
    pub agents: Vec<String>,
    #[serde(default)]
    pub git: Option<GitIdentity>,
    #[serde(default)]
    pub programs: bool,
    #[serde(default)]
    pub audio: bool,
    /// "Navegador das tarefas": its download, once its sandbox is allowed.
    #[serde(default)]
    pub browser: bool,
}

/// What this machine was asked to prepare and how far it got.
#[derive(Default)]
pub struct Prepare {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    snapshot: Snapshot,
    /// Whether the one installer queue runs (set and cleared under the
    /// same lock as the steps, so two queues never run).
    running: bool,
}

impl Inner {
    fn shown(&self) -> Snapshot {
        Snapshot {
            programs: Some(code_programs::shown(self.snapshot.programs.as_ref())),
            audio: machine_audio::shown(self.snapshot.audio.as_ref()),
            browser: machine_browser::shown(self.snapshot.browser.as_ref()),
            ..self.snapshot.clone()
        }
    }
}

pub fn shared() -> Arc<Prepare> {
    static SHARED: OnceLock<Arc<Prepare>> = OnceLock::new();
    SHARED.get_or_init(|| Arc::new(Prepare::default())).clone()
}

impl Prepare {
    pub fn snapshot(&self) -> Snapshot {
        self.inner
            .lock()
            .map(|inner| inner.shown())
            .unwrap_or_default()
    }

    /// Queues the agents not already waiting, installing or installed, and
    /// starts the queue unless it runs; `audio` goes after them all.
    /// `install_antigravity` is DCC's own
    /// installer of Antigravity's verified runtime.
    pub fn ask<F, Fut>(
        self: &Arc<Self>,
        &Request {
            ref agents,
            programs,
            audio,
            browser,
            ..
        }: &Request,
        install_antigravity: F,
    ) -> Snapshot
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: std::future::Future<Output = Result<(), String>> + Send,
    {
        let (snapshot, start) = {
            let Ok(mut inner) = self.inner.lock() else {
                return Snapshot::default();
            };
            for id in agents.iter().filter(|id| installable(id)) {
                let busy = matches!(
                    inner.snapshot.agents.get(id),
                    Some(Step::Waiting | Step::Installing | Step::Installed)
                );
                if !busy {
                    inner.snapshot.agents.insert(id.clone(), Step::Waiting);
                }
            }
            if programs
                && matches!(
                    inner.shown().programs,
                    Some(ProgramsStep::Missing | ProgramsStep::Failed { .. })
                )
            {
                inner.snapshot.programs = Some(ProgramsStep::Waiting);
            }
            if audio
                && matches!(
                    inner.shown().audio,
                    Some(AudioStep::Missing | AudioStep::Failed { .. })
                )
            {
                inner.snapshot.audio = Some(AudioStep::Waiting);
            }
            if browser
                && matches!(
                    inner.shown().browser,
                    Some(BrowserStep::Missing | BrowserStep::Failed { .. })
                )
            {
                inner.snapshot.browser = Some(BrowserStep::Waiting);
            }
            let waiting = inner.snapshot.programs == Some(ProgramsStep::Waiting)
                || inner.snapshot.audio == Some(AudioStep::Waiting)
                || inner.snapshot.browser == Some(BrowserStep::Waiting)
                || inner
                    .snapshot
                    .agents
                    .values()
                    .any(|step| *step == Step::Waiting);
            let start = waiting && !inner.running;
            if start {
                inner.running = true;
            }
            (inner.shown(), start)
        };
        if start {
            let this = self.clone();
            tokio::spawn(async move { this.drain(install_antigravity).await });
        }
        snapshot
    }

    /// What waits next, now installing; `None` ends the queue.
    fn next(&self) -> Option<Job> {
        let mut inner = self.inner.lock().ok()?;
        if inner.snapshot.programs == Some(ProgramsStep::Waiting) {
            inner.snapshot.programs = Some(ProgramsStep::Installing);
            return Some(Job::Programs);
        }
        let id = inner
            .snapshot
            .agents
            .iter()
            .find(|(_, step)| **step == Step::Waiting)
            .map(|(id, _)| id.clone());
        if let Some(id) = id {
            inner.snapshot.agents.insert(id.clone(), Step::Installing);
            return Some(Job::Agent(id));
        }
        if inner.snapshot.audio == Some(AudioStep::Waiting) {
            inner.snapshot.audio = Some(AudioStep::Installing { percent: 0 });
            return Some(Job::Audio);
        }
        if inner.snapshot.browser == Some(BrowserStep::Waiting) {
            inner.snapshot.browser = Some(BrowserStep::Installing { percent: 0 });
            return Some(Job::Browser);
        }
        inner.running = false;
        None
    }

    fn set(&self, id: &str, step: Step) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.snapshot.agents.insert(id.to_string(), step);
        }
    }

    fn set_browser(&self, step: BrowserStep) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.snapshot.browser = Some(step);
        }
    }

    fn set_audio(&self, step: AudioStep) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.snapshot.audio = Some(step);
        }
    }

    async fn drain<F, Fut>(self: Arc<Self>, install_antigravity: F)
    where
        F: Fn() -> Fut + Send + Sync,
        Fut: std::future::Future<Output = Result<(), String>> + Send,
    {
        while let Some(job) = self.next() {
            let id = match job {
                Job::Agent(id) => id,
                Job::Programs => {
                    let step = match code_programs::ensure_both().await {
                        Ok(()) => ProgramsStep::Installed,
                        Err(message) => ProgramsStep::Failed { message },
                    };
                    if let Ok(mut inner) = self.inner.lock() {
                        inner.snapshot.programs = Some(step);
                    }
                    continue;
                }
                Job::Audio => {
                    self.set_audio(match run_installer(&machine_audio::installer()).await {
                        Ok(()) => AudioStep::Installed,
                        Err(message) => AudioStep::Failed { message },
                    });
                    continue;
                }
                Job::Browser => {
                    self.set_browser(match machine_browser_install::install().await {
                        // The disk says it is ready from now on.
                        Ok(()) => BrowserStep::Missing,
                        Err(message) => BrowserStep::Failed { message },
                    });
                    continue;
                }
            };
            let done = if id == "antigravity" {
                install_antigravity().await
            } else {
                match installer(&id) {
                    Some(script) => run_installer(&script).await,
                    None => Err("DCC não sabe instalar este agente aqui.".into()),
                }
            };
            self.set(
                &id,
                match done {
                    Ok(()) => Step::Installed,
                    Err(message) => Step::Failed { message },
                },
            );
        }
    }

    pub fn set_git(&self, step: GitStep) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.snapshot.git = Some(step);
        }
    }
}

/// A login shell from the home folder, so the installer sees the PATH the
/// person's own terminal would; `~/.local/bin` first, where they all land.
pub(crate) async fn run_installer(script: &str) -> Result<(), String> {
    let home = std::env::var("HOME").map_err(|_| "HOME não está definido".to_string())?;
    let script = format!("export PATH=\"$HOME/.local/bin:$PATH\"\n{script}");
    // The login shell gives the PATH and leaves: a script's own `exit` there
    // would run the machine's `.bash_logout`, whose failure (Ubuntu clears a
    // screen that is not there) would pass for the script's.
    let child = Command::new("bash")
        .args(["-lc", r#"exec bash -c "$1""#, "dcc"])
        .arg(script)
        .current_dir(&home)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(INSTALL_TIMEOUT, child)
        .await
        .map_err(|_| "O instalador passou de 15 minutos e foi parado.".to_string())?
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(());
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Err(tail(&text))
}

/// The end of what an installer printed, which is where it says why.
fn tail(text: &str) -> String {
    let text = text.trim();
    let start = text
        .char_indices()
        .rev()
        .nth(TAIL.saturating_sub(1))
        .map_or(0, |(at, _)| at);
    let tail = text[start..].trim();
    if tail.is_empty() {
        "O instalador falhou sem dizer por quê.".into()
    } else {
        tail.to_string()
    }
}

/// `git config --global <key>` here, `None` when unset.
async fn git_global(key: &str) -> Option<String> {
    let output = Command::new("git")
        .args(["config", "--global", "--get", key])
        .output()
        .await
        .ok()?;
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!value.is_empty()).then_some(value)
}

/// The desktop's git name and e-mail become this machine's global ones,
/// unless it has its own (never overwritten).
pub async fn copy_git_identity(identity: &GitIdentity) -> GitStep {
    let (name, email) = (
        git_global("user.name").await,
        git_global("user.email").await,
    );
    let (name, email) = if identity.replace {
        (None, None)
    } else {
        (name, email)
    };
    if let (Some(name), Some(email)) = (&name, &email) {
        return GitStep::Kept {
            name: name.clone(),
            email: email.clone(),
        };
    }
    let name = name.unwrap_or_else(|| identity.name.trim().to_string());
    let email = email.unwrap_or_else(|| identity.email.trim().to_string());
    if name.is_empty() || email.is_empty() {
        return GitStep::Failed {
            message: "O nome ou o e-mail do git veio vazio.".into(),
        };
    }
    for (key, value) in [("user.name", &name), ("user.email", &email)] {
        let set = Command::new("git")
            .args(["config", "--global", key, value])
            .output()
            .await;
        match set {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                return GitStep::Failed {
                    message: tail(&String::from_utf8_lossy(&output.stderr)),
                };
            }
            Err(error) => {
                return GitStep::Failed {
                    message: error.to_string(),
                };
            }
        }
    }
    GitStep::Copied { name, email }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn every_agent_dcc_runs_has_a_way_in() {
        for id in [
            "claude_code",
            "codex",
            "cursor",
            "grok",
            "droid",
            "gemini",
            "antigravity",
        ] {
            assert!(installable(id), "{id}");
        }
        assert!(!installable("nope"));
        // Gemini brings Node along when the machine has no npm.
        let gemini = installer("gemini").unwrap();
        assert!(gemini.contains("SHASUMS256.txt") && gemini.contains("sha256sum -c"));
        assert!(gemini.contains("--prefix \"$HOME/.local\" @google/gemini-cli"));
        assert!(!gemini.contains("sudo"));
    }

    #[test]
    fn a_failure_shows_where_the_installer_said_why() {
        let long = format!("{}\nerro: sem rede", "x".repeat(2000));
        let tail = tail(&long);
        assert!(tail.ends_with("erro: sem rede"));
        assert!(tail.chars().count() <= TAIL);
        assert_eq!(tail_of_nothing(), "O instalador falhou sem dizer por quê.");
    }

    fn tail_of_nothing() -> String {
        tail("  \n ")
    }

    fn only(agent: &str) -> Request {
        Request {
            agents: vec![agent.into()],
            ..Request::default()
        }
    }

    #[tokio::test]
    async fn one_queue_installs_each_agent_once() {
        let prepare = Arc::new(Prepare::default());
        let calls = Arc::new(AtomicUsize::new(0));
        let counted = calls.clone();
        let install = move || {
            let counted = counted.clone();
            async move {
                counted.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
        };
        let first = prepare.ask(
            &Request {
                agents: vec!["antigravity".into(), "nope".into()],
                ..Request::default()
            },
            install.clone(),
        );
        assert!(!first.agents.contains_key("nope"));
        // Asked again while queued or done: not installed twice.
        prepare.ask(&only("antigravity"), install);
        for _ in 0..50 {
            if prepare.snapshot().agents.get("antigravity") == Some(&Step::Installed) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            prepare.snapshot().agents.get("antigravity"),
            Some(&Step::Installed)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_install_can_be_asked_again() {
        let prepare = Arc::new(Prepare::default());
        let fail = || async { Err::<(), String>("sem rede".into()) };
        prepare.ask(&only("antigravity"), fail);
        for _ in 0..50 {
            if matches!(
                prepare.snapshot().agents.get("antigravity"),
                Some(Step::Failed { .. })
            ) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let again = prepare.ask(&only("antigravity"), || async { Ok(()) });
        assert!(matches!(
            again.agents.get("antigravity"),
            Some(Step::Waiting | Step::Installing | Step::Installed)
        ));
    }
}
