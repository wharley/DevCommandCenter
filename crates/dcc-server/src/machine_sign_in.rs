//! "Entrar" on this machine from the paired desktop (`docs/mockups/
//! provedores-preparar-maquina.html`, screen 3, local; Orca's host sign-in):
//! this server runs the CLI's own login here, reads from what it prints the
//! link and the one-time code the person needs, hands them to the desktop,
//! passes back a pasted code (Claude) and says when the login ended. The
//! login is kept here; nothing of the desktop's is copied.
//!
//! - one-time code: Codex (`codex login --device-auth`), the code hosts
//!   (`gh auth login --web`, `glab auth login --device`; `account_id` is
//!   the host);
//! - link and pasted code: Claude (`claude auth login --claudeai`);
//! - also a one-time code: AWS (`aws sso login`), for one of the commands
//!   this machine keeps on (`always_on`);
//! - link only, the CLI waits for the browser: Grok, Cursor.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use dcc_core::domain::forge::ForgeCliProvider;
use dcc_infra::forge::{
    account_sign_in, clone_access, provider_id, provider_of_id, resolve_cli_binary,
};
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::{ChildStdin, Command};
use tokio::sync::{mpsc, oneshot};

/// A CLI that shows no link within this is not going to.
const PROMPT_TIMEOUT: Duration = Duration::from_secs(60);
/// Codex's device code lasts 15 minutes; the others wait about as long.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// An ended flow stays readable this long.
const KEEP_ENDED: Duration = Duration::from_secs(10 * 60);
const MAX_SCAN: usize = 8_000;
const TAIL: usize = 600;

/// How a provider's login reaches the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A code typed on the maker's page.
    OneTimeCode,
    /// A link whose page shows a code to paste back.
    PastedCode,
    /// A link; the CLI notices by itself.
    Link,
}

pub fn kind(provider_id: &str) -> Option<Kind> {
    Some(match provider_id {
        "codex" | "github" | "gitlab" | "aws" => Kind::OneTimeCode,
        "claude_code" => Kind::PastedCode,
        "grok" | "cursor" => Kind::Link,
        _ => return None,
    })
}

/// A login's program, its arguments and its own environment.
type Login = (&'static str, Vec<&'static str>, Vec<(String, String)>);

/// The login command and its own environment.
fn command(provider_id: &str, browser: &str) -> Option<Login> {
    let no_browser = |keys: &[&str]| -> Vec<(String, String)> {
        keys.iter()
            .map(|key| (key.to_string(), browser.to_string()))
            .collect()
    };
    Some(match provider_id {
        "codex" => ("codex", vec!["login", "--device-auth"], Vec::new()),
        "aws" => (
            "aws",
            vec!["sso", "login", "--no-browser", "--use-device-code"],
            Vec::new(),
        ),
        "claude_code" => (
            "claude",
            vec!["auth", "login", "--claudeai"],
            no_browser(&["BROWSER"]),
        ),
        "grok" => (
            "grok",
            vec!["login", "--device-auth"],
            no_browser(&["BROWSER"]),
        ),
        "cursor" => (
            "cursor-agent",
            vec!["login"],
            vec![("NO_OPEN_BROWSER".into(), "1".into())],
        ),
        _ => return None,
    })
}

/// The login of a code host, by the program found (or installed) here.
async fn forge_command(
    provider: ForgeCliProvider,
    host: &str,
    browser: &str,
) -> Result<(PathBuf, Vec<String>, Vec<(String, String)>), String> {
    let program = match provider {
        ForgeCliProvider::Github => "gh",
        ForgeCliProvider::Gitlab => "glab",
    };
    crate::code_programs::ensure(program).await?;
    let cli = resolve_cli_binary(program)?;
    let words = match provider {
        ForgeCliProvider::Github => format!("auth login -h {host} -p https --web"),
        ForgeCliProvider::Gitlab => format!(
            "auth login --hostname {host} --git-protocol https --api-protocol https --device"
        ),
    };
    let mut args: Vec<String> = words.split(' ').map(str::to_string).collect();
    // A newer `gh` asks for a login that renews itself. Every program here
    // that holds one would sign the others out at each renewal: the agent
    // that got it at its start, and the person's other computers.
    if provider == ForgeCliProvider::Github {
        let help = Command::new(&cli)
            .args(["auth", "login", "--help"])
            .output()
            .await;
        if help.is_ok_and(|help| String::from_utf8_lossy(&help.stdout).contains("--no-expiring")) {
            args.push("--no-expiring".into());
        }
    }
    let env = ["GH_BROWSER", "BROWSER"]
        .iter()
        .map(|key| (key.to_string(), browser.to_string()))
        .collect();
    Ok((cli, args, env))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum State {
    Starting,
    /// What the person opens, the code they type there (one-time code) and
    /// whether the page's code is pasted back here.
    #[serde(rename_all = "camelCase")]
    Prompt {
        url: String,
        user_code: Option<String>,
        needs_code: bool,
    },
    Verifying,
    SignedIn,
    Failed {
        message: String,
    },
    Cancelled,
}

impl State {
    fn ended(&self) -> bool {
        matches!(
            self,
            State::SignedIn | State::Failed { .. } | State::Cancelled
        )
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Flow {
    pub id: String,
    pub provider_id: String,
    pub account_id: Option<String>,
    #[serde(flatten)]
    pub state: State,
}

/// What follows a login that worked.
type Done = Box<dyn FnOnce() + Send>;

struct Entry {
    flow: Flow,
    code: Option<mpsc::UnboundedSender<String>>,
    cancel: Option<oneshot::Sender<()>>,
    ended_at: Option<Instant>,
}

#[derive(Default)]
pub struct SignIns {
    flows: Mutex<HashMap<String, Entry>>,
}

pub fn shared() -> Arc<SignIns> {
    static SHARED: OnceLock<Arc<SignIns>> = OnceLock::new();
    SHARED.get_or_init(|| Arc::new(SignIns::default())).clone()
}

impl SignIns {
    pub fn get(&self, id: &str) -> Option<Flow> {
        let mut flows = self.flows.lock().ok()?;
        flows.retain(|_, entry| entry.ended_at.is_none_or(|at| at.elapsed() < KEEP_ENDED));
        flows.get(id).map(|entry| entry.flow.clone())
    }

    fn set(&self, id: &str, state: State) {
        let Ok(mut flows) = self.flows.lock() else {
            return;
        };
        let Some(entry) = flows.get_mut(id) else {
            return;
        };
        // An ended flow stays as it ended.
        if entry.flow.state.ended() {
            return;
        }
        if state.ended() {
            entry.ended_at = Some(Instant::now());
            entry.code = None;
            entry.cancel = None;
        }
        entry.flow.state = state;
    }

    fn state(&self, id: &str) -> Option<State> {
        self.flows
            .lock()
            .ok()?
            .get(id)
            .map(|entry| entry.flow.state.clone())
    }

    /// Starts the login, or answers the one already running for the same
    /// provider and account.
    pub fn start(
        self: &Arc<Self>,
        provider_id: &str,
        account_id: Option<String>,
        env: Vec<(String, String)>,
    ) -> Result<Flow, String> {
        self.launch(provider_id, account_id, env, None)
    }

    /// Signs in to a code host; `done` runs once it worked, before the
    /// person is told so.
    pub fn start_forge(
        self: &Arc<Self>,
        provider: ForgeCliProvider,
        host: &str,
        done: impl FnOnce() + Send + 'static,
    ) -> Result<Flow, String> {
        self.launch(
            provider_id(provider),
            Some(host.to_string()),
            Vec::new(),
            Some(Box::new(done)),
        )
    }

    fn launch(
        self: &Arc<Self>,
        provider_id: &str,
        account_id: Option<String>,
        env: Vec<(String, String)>,
        done: Option<Done>,
    ) -> Result<Flow, String> {
        let kind = kind(provider_id)
            .ok_or_else(|| format!("DCC não sabe entrar no {provider_id} daqui."))?;
        let mut flows = self.flows.lock().map_err(|error| error.to_string())?;
        if let Some(running) = flows.values().find(|entry| {
            entry.flow.provider_id == provider_id
                && entry.flow.account_id == account_id
                && !entry.flow.state.ended()
        }) {
            return Ok(running.flow.clone());
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let flow = Flow {
            id: id.clone(),
            provider_id: provider_id.to_string(),
            account_id: account_id.clone(),
            state: State::Starting,
        };
        let (code_tx, code_rx) = mpsc::unbounded_channel();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        flows.insert(
            id.clone(),
            Entry {
                flow: flow.clone(),
                code: Some(code_tx),
                cancel: Some(cancel_tx),
                ended_at: None,
            },
        );
        drop(flows);
        let this = self.clone();
        let provider = provider_id.to_string();
        tokio::spawn(async move {
            let outcome = match (provider_of_id(&provider), account_id) {
                (Some(forge), Some(host)) => {
                    this.run_forge(&id, forge, &host, code_rx, cancel_rx, done)
                        .await
                }
                _ => {
                    this.run(&id, &provider, kind, env, code_rx, cancel_rx)
                        .await
                }
            };
            this.set(&id, outcome);
        });
        Ok(flow)
    }

    /// The code the person pasted (Claude), passed to the login.
    pub fn submit_code(&self, id: &str, code: &str) -> Result<Flow, String> {
        let code = code.split_whitespace().collect::<String>();
        if code.is_empty() {
            return Err("Cole o código que a página mostrou.".into());
        }
        {
            let flows = self.flows.lock().map_err(|error| error.to_string())?;
            let entry = flows.get(id).ok_or("Este login já acabou.")?;
            let sender = entry.code.as_ref().ok_or("Este login já acabou.")?;
            sender
                .send(code)
                .map_err(|_| "Este login já acabou.".to_string())?;
        }
        self.set(id, State::Verifying);
        self.get(id).ok_or_else(|| "Este login já acabou.".into())
    }

    pub fn cancel(&self, id: &str) {
        if let Ok(mut flows) = self.flows.lock() {
            if let Some(cancel) = flows.get_mut(id).and_then(|entry| entry.cancel.take()) {
                let _ = cancel.send(());
            }
        }
        self.set(id, State::Cancelled);
    }

    async fn run_forge(
        &self,
        id: &str,
        provider: ForgeCliProvider,
        host: &str,
        codes: mpsc::UnboundedReceiver<String>,
        cancel: oneshot::Receiver<()>,
        done: Option<Done>,
    ) -> State {
        let asked = host.to_string();
        let before = tokio::task::spawn_blocking(move || {
            if clone_access::reaches(&asked) {
                Ok(account_sign_in::active_login(provider, &asked))
            } else {
                Err(account_sign_in::unreachable(&asked))
            }
        })
        .await
        .unwrap_or_else(|error| Err(error.to_string()));
        let ready = before.and_then(|before| Ok((before, no_browser()?)));
        let (before, browser) = match ready {
            Ok(ready) => ready,
            Err(message) => return State::Failed { message },
        };
        let login = match forge_command(provider, host, &browser).await {
            Ok(login) => login,
            Err(message) => return State::Failed { message },
        };
        let outcome = self
            .drive(id, Reads::Forge(host), login, codes, cancel)
            .await;
        if outcome != State::SignedIn {
            return outcome;
        }
        self.set(id, State::Verifying);
        let host = host.to_string();
        let settled = tokio::task::spawn_blocking(move || {
            account_sign_in::settle(provider, &host, before.as_deref())?;
            if let Some(done) = done {
                done();
            }
            Ok(())
        })
        .await
        .unwrap_or_else(|error| Err(error.to_string()));
        match settled {
            Ok(()) => State::SignedIn,
            Err(message) => State::Failed { message },
        }
    }

    async fn run(
        &self,
        id: &str,
        provider: &str,
        kind: Kind,
        env: Vec<(String, String)>,
        codes: mpsc::UnboundedReceiver<String>,
        cancel: oneshot::Receiver<()>,
    ) -> State {
        let browser = match no_browser() {
            Ok(path) => path,
            Err(message) => return State::Failed { message },
        };
        let Some((program, args, own_env)) = command(provider, &browser) else {
            return State::Failed {
                message: format!("DCC não sabe entrar no {provider} daqui."),
            };
        };
        let login = (
            PathBuf::from(program),
            args.into_iter().map(str::to_string).collect(),
            own_env.into_iter().chain(env).collect(),
        );
        self.drive(id, Reads::Cli(kind), login, codes, cancel).await
    }

    /// Runs a login to its end, telling what the person needs on the way.
    async fn drive(
        &self,
        id: &str,
        reads: Reads<'_>,
        (program, args, env): (PathBuf, Vec<String>, Vec<(String, String)>),
        mut codes: mpsc::UnboundedReceiver<String>,
        mut cancel: oneshot::Receiver<()>,
    ) -> State {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        let mut child = match Command::new(&program)
            .args(&args)
            .envs(env)
            .env("PATH", crate::always_on::search_path())
            .current_dir(&home)
            .stdin(if reads == Reads::Cli(Kind::PastedCode) {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                return State::Failed {
                    message: format!(
                        "Não deu para rodar {} nesta máquina: {error}",
                        program.display()
                    ),
                }
            }
        };
        let mut stdin: Option<ChildStdin> = child.stdin.take();
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<String>();
        if let Some(stdout) = child.stdout.take() {
            tokio::spawn(pump(stdout, out_tx.clone()));
        }
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(pump(stderr, out_tx));
        }
        let started = Instant::now();
        let mut printed = String::new();
        let mut prompted = false;
        let mut code_sent = false;
        let mut streams_open = true;
        loop {
            let wait = if prompted {
                LOGIN_TIMEOUT.saturating_sub(started.elapsed())
            } else {
                PROMPT_TIMEOUT.saturating_sub(started.elapsed())
            };
            tokio::select! {
                _ = &mut cancel => {
                    let _ = child.kill().await;
                    return State::Cancelled;
                }
                _ = tokio::time::sleep(wait) => {
                    let _ = child.kill().await;
                    return State::Failed {
                        message: if prompted {
                            "O login passou de 15 minutos sem terminar. Comece de novo.".into()
                        } else {
                            format!(
                                "O login não mostrou um link em 1 minuto. O que ele disse: {}",
                                tail(&plain(&printed))
                            )
                        },
                    };
                }
                chunk = out_rx.recv(), if streams_open => match chunk {
                    Some(chunk) => {
                        printed.push_str(&chunk);
                        if printed.len() > MAX_SCAN {
                            let cut = printed.len() - MAX_SCAN;
                            let cut = (cut..printed.len()).find(|at| printed.is_char_boundary(*at)).unwrap_or(0);
                            printed.drain(..cut);
                        }
                        if !prompted {
                            if let Some(state) = reads.prompt(&plain(&printed)) {
                                prompted = true;
                                self.set(id, state);
                            }
                        }
                    }
                    None => streams_open = false,
                },
                code = codes.recv(), if stdin.is_some() => {
                    if let (Some(code), Some(pipe)) = (code, stdin.as_mut()) {
                        code_sent = pipe.write_all(format!("{code}\n").as_bytes()).await.is_ok()
                            && pipe.flush().await.is_ok();
                    }
                }
                status = child.wait() => {
                    let ok = status.map(|status| status.success()).unwrap_or(false);
                    if self.state(id) == Some(State::Cancelled) {
                        return State::Cancelled;
                    }
                    return if ok {
                        State::SignedIn
                    } else if code_sent {
                        State::Failed {
                            message: "O Claude não aceitou esse código. Comece o login de novo.".into(),
                        }
                    } else {
                        State::Failed { message: tail(&plain(&printed)) }
                    };
                }
            }
        }
    }
}

async fn pump(mut stream: impl AsyncRead + Unpin, out: mpsc::UnboundedSender<String>) {
    let mut buffer = [0u8; 4096];
    loop {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => {
                if out
                    .send(String::from_utf8_lossy(&buffer[..read]).into_owned())
                    .is_err()
                {
                    return;
                }
            }
        }
    }
}

/// A browser that opens nothing: the link goes to the desktop instead.
fn no_browser() -> Result<String, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME não está definido".to_string())?;
    let dir = std::path::Path::new(&home).join(".dcc").join("tmp");
    std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    let path = dir.join("no-browser.sh");
    if !path.exists() {
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").map_err(|error| error.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                .map_err(|error| error.to_string())?;
        }
    }
    Ok(path.display().to_string())
}

/// Text without terminal colors and cursor moves.
pub(crate) fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() || c == '~' {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                while let Some(c) = chars.next() {
                    if c == '\u{7}' || (c == '\u{1b}' && chars.peek() == Some(&'\\')) {
                        chars.next_if_eq(&'\\');
                        break;
                    }
                }
            }
            _ => {
                chars.next();
            }
        }
    }
    out
}

/// Every complete `https://` link (followed by whitespace, so one cut
/// between two reads is never taken).
fn links(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("https://") {
        let after = &rest[at..];
        match after.find(char::is_whitespace) {
            Some(end) => {
                found.push(after[..end].trim_end_matches(['.', ',', ')']).to_string());
                rest = &after[end..];
            }
            None => break,
        }
    }
    found
}

fn host(url: &str) -> &str {
    url.trim_start_matches("https://")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
}

/// `ABCD-1234` style, complete (followed by whitespace).
fn one_time_code(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace())
        .zip(text.split(|c: char| c.is_whitespace()).skip(1))
        .map(|(word, _)| word)
        .find(|word| {
            let parts: Vec<&str> = word.split('-').collect();
            parts.len() >= 2
                && parts.iter().all(|part| {
                    part.len() >= 4
                        && part
                            .chars()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
                })
        })
        .map(str::to_string)
}

/// Whose words the login prints.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reads<'a> {
    Cli(Kind),
    /// `gh` or `glab`, for this host.
    Forge(&'a str),
}

impl Reads<'_> {
    fn prompt(self, text: &str) -> Option<State> {
        match self {
            Reads::Cli(kind) => prompt(kind, text),
            Reads::Forge(host) => forge_prompt(host, text),
        }
    }
}

/// "First copy your one-time code: CODE", then a link of that host. A
/// GitLab code has no dash, so it is the word after the marker.
fn forge_prompt(expected: &str, text: &str) -> Option<State> {
    let after = text.split_once("one-time code:")?.1.trim_start();
    let code = &after[..after.find(char::is_whitespace)?];
    let url = links(after).into_iter().find(|url| host(url) == expected)?;
    Some(State::Prompt {
        url,
        user_code: Some(code.to_string()),
        needs_code: false,
    })
}

/// What the person needs, once the login printed it all.
fn prompt(kind: Kind, text: &str) -> Option<State> {
    match kind {
        Kind::OneTimeCode => {
            let lower = text.to_lowercase();
            let marker = lower
                .find("one-time code")
                .or_else(|| lower.find("enter the code"))?;
            let code = one_time_code(&text[marker..])?;
            let url = links(text).into_iter().find(|url| {
                host(url) == "auth.openai.com"
                    || host(url).ends_with(".amazonaws.com")
                    || host(url).ends_with(".awsapps.com")
            })?;
            Some(State::Prompt {
                url,
                user_code: Some(code),
                needs_code: false,
            })
        }
        Kind::PastedCode => {
            let url = links(text).into_iter().find(|url| {
                let path = url
                    .trim_start_matches("https://")
                    .trim_start_matches(host(url));
                matches!(host(url), "claude.ai" | "claude.com")
                    && (path.starts_with("/oauth/authorize")
                        || path.starts_with("/cai/oauth/authorize"))
            })?;
            Some(State::Prompt {
                url,
                user_code: None,
                needs_code: true,
            })
        }
        Kind::Link => {
            let url = links(text).into_iter().next()?;
            Some(State::Prompt {
                url,
                user_code: None,
                needs_code: false,
            })
        }
    }
}

fn tail(text: &str) -> String {
    let text = text.trim();
    let start = text
        .char_indices()
        .rev()
        .nth(TAIL.saturating_sub(1))
        .map_or(0, |(at, _)| at);
    let tail = text[start..].trim();
    if tail.is_empty() {
        "O login terminou sem dizer por quê.".into()
    } else {
        tail.to_string()
    }
}

/// This machine's GitHub CLI and who it is signed in as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHub {
    pub installed: bool,
    pub signed_in: bool,
    pub user: Option<String>,
}

pub async fn github() -> GitHub {
    let output = Command::new("gh")
        .args(["auth", "status", "-h", "github.com"])
        .env("PATH", dcc_providers::cli_search_path())
        .output()
        .await;
    let Ok(output) = output else {
        return GitHub {
            installed: false,
            signed_in: false,
            user: None,
        };
    };
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    GitHub {
        installed: true,
        signed_in: output.status.success(),
        user: output
            .status
            .success()
            .then(|| github_user(&text))
            .flatten(),
    }
}

/// "Logged in to github.com account NAME" (newer gh) or "… as NAME" (older).
fn github_user(text: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.split("Logged in to github.com").nth(1)?.trim_start();
        let rest = rest
            .strip_prefix("account ")
            .or_else(|| rest.strip_prefix("as "))?;
        rest.split_whitespace()
            .next()
            .map(|name| name.trim_end_matches(['.', ',']).to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    // What each CLI printed on the VPS on 2026-12-17 (codes changed).
    const CODEX: &str = "\u{1b}[0mWelcome to Codex [v\u{1b}[90m0.178.0\u{1b}[0m]\n\nFollow these steps to sign in with ChatGPT using device code authorization:\n\n1. Open this link in your browser and sign in to your account\n   \u{1b}[94mhttps://auth.openai.com/codex/device\u{1b}[0m\n\n2. Enter this one-time code \u{1b}[90m(expires in 15 minutes)\u{1b}[0m\n   \u{1b}[94mAB12-CD34\u{1b}[0m\n\n";
    const GH: &str = "\n! First copy your one-time code: 1A2B-3C4D\nOpen this URL to continue in your web browser: https://github.com/login/device\n";
    // As glab 1.141 writes it.
    const GLAB: &str = "\nFirst copy your one-time code: 0A44L90H\nThen open this URL on any device to authorize: https://gitlab.com/oauth/device\n\nWaiting for authorization...\n";
    // As `aws sso login --no-browser --use-device-code` 2.35.1 writes it.
    const AWS: &str = "Browser will not be automatically opened.\nPlease visit the following URL:\n\nhttps://device.sso.us-east-1.amazonaws.com/\n\nThen enter the code:\n\nABCD-EFGH\n\nAlternatively, you may visit the following URL which will autofill the code upon loading:\nhttps://device.sso.us-east-1.amazonaws.com/?user_code=ABCD-EFGH\n";
    const CLAUDE: &str = "Opening browser to sign in…\nIf the browser didn't open, visit:\nhttps://claude.ai/oauth/authorize?code=true&state=x\nPaste code here if prompted > ";
    const CURSOR: &str = "Starting login process...\nOpen a browser and navigate to this link: https://cursor.com/loginDeepControl?challenge=abc&uuid=1&mode=login\n";

    #[test]
    fn each_login_is_read_from_what_its_cli_prints() {
        assert_eq!(
            prompt(Kind::OneTimeCode, &plain(CODEX)),
            Some(State::Prompt {
                url: "https://auth.openai.com/codex/device".into(),
                user_code: Some("AB12-CD34".into()),
                needs_code: false,
            })
        );
        assert_eq!(
            forge_prompt("github.com", &plain(GH)),
            Some(State::Prompt {
                url: "https://github.com/login/device".into(),
                user_code: Some("1A2B-3C4D".into()),
                needs_code: false,
            })
        );
        assert_eq!(
            forge_prompt("gitlab.com", &plain(GLAB)),
            Some(State::Prompt {
                url: "https://gitlab.com/oauth/device".into(),
                user_code: Some("0A44L90H".into()),
                needs_code: false,
            })
        );
        // Another host's link is not where this login goes.
        assert_eq!(forge_prompt("ghe.acme.com", &plain(GH)), None);
        assert_eq!(
            prompt(Kind::OneTimeCode, AWS),
            Some(State::Prompt {
                url: "https://device.sso.us-east-1.amazonaws.com/".into(),
                user_code: Some("ABCD-EFGH".into()),
                needs_code: false,
            })
        );
        assert_eq!(
            prompt(Kind::PastedCode, CLAUDE),
            Some(State::Prompt {
                url: "https://claude.ai/oauth/authorize?code=true&state=x".into(),
                user_code: None,
                needs_code: true,
            })
        );
        assert_eq!(
            prompt(Kind::Link, CURSOR),
            Some(State::Prompt {
                url: "https://cursor.com/loginDeepControl?challenge=abc&uuid=1&mode=login".into(),
                user_code: None,
                needs_code: false,
            })
        );
    }

    #[test]
    fn a_half_printed_link_or_code_waits_for_the_rest() {
        // The code not yet followed by anything: it may still be growing.
        let cut = &CODEX[..CODEX.find("AB12-CD34").unwrap() + 6];
        assert_eq!(prompt(Kind::OneTimeCode, &plain(cut)), None);
        assert_eq!(
            prompt(Kind::PastedCode, "visit:\nhttps://claude.ai/oauth/auth"),
            None
        );
        // A link of another site is not Claude's.
        assert_eq!(
            prompt(Kind::PastedCode, "https://example.com/oauth/authorize \n"),
            None
        );
    }

    #[test]
    fn github_says_who_is_signed_in_in_old_and_new_words() {
        assert_eq!(
            github_user("github.com\n  ✓ Logged in to github.com account wharley (keyring)\n"),
            Some("wharley".into())
        );
        assert_eq!(
            github_user(
                "  ✓ Logged in to github.com as wharley (/home/dcc/.config/gh/hosts.yml)\n"
            ),
            Some("wharley".into())
        );
        assert_eq!(
            github_user("You are not logged into any GitHub hosts."),
            None
        );
    }

    #[test]
    fn only_known_logins_start() {
        for id in ["codex", "claude_code", "grok", "cursor"] {
            assert!(kind(id).is_some() && command(id, "/x").is_some(), "{id}");
        }
        assert!(kind("github").is_some() && kind("gitlab").is_some());
        assert!(kind("gemini").is_none());
    }

    #[test]
    fn the_desktop_reads_a_flow_with_its_state_beside_it() {
        let flow = Flow {
            id: "f".into(),
            provider_id: "codex".into(),
            account_id: None,
            state: State::Prompt {
                url: "https://auth.openai.com/codex/device".into(),
                user_code: Some("AB12-CD34".into()),
                needs_code: false,
            },
        };
        assert_eq!(
            serde_json::to_value(&flow).unwrap(),
            serde_json::json!({
                "id": "f", "providerId": "codex", "accountId": null,
                "state": "prompt", "url": "https://auth.openai.com/codex/device",
                "userCode": "AB12-CD34", "needsCode": false
            })
        );
        let signed = serde_json::to_value(State::SignedIn).unwrap();
        assert_eq!(signed, serde_json::json!({ "state": "signedIn" }));
    }

    #[tokio::test]
    async fn a_cancelled_flow_stays_cancelled() {
        let sign_ins = Arc::new(SignIns::default());
        let (code_tx, _code_rx) = mpsc::unbounded_channel();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        sign_ins.flows.lock().unwrap().insert(
            "f".into(),
            Entry {
                flow: Flow {
                    id: "f".into(),
                    provider_id: "codex".into(),
                    account_id: None,
                    state: State::Starting,
                },
                code: Some(code_tx),
                cancel: Some(cancel_tx),
                ended_at: None,
            },
        );
        sign_ins.cancel("f");
        assert!(cancel_rx.await.is_ok());
        sign_ins.set("f", State::SignedIn);
        assert_eq!(sign_ins.get("f").unwrap().state, State::Cancelled);
        assert!(sign_ins.submit_code("f", "x").is_err());
    }
}
