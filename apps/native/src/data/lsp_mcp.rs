//! `dcc_diagnostics` answered by the editor's servers (B6, slice 6): the
//! agent's checkout matched to the running servers' ones, the clean open
//! files re-read from disk, then the settled errors as text.

use std::sync::Arc;

use dcc_infra::lsp::Severity;
use dcc_server::diagnostics_tool::{DiagnosticsFuture, DiagnosticsHost};
use futures::StreamExt;
use futures::channel::{mpsc, oneshot};
use gpui::{App, AsyncApp, WeakEntity};

use super::{LspHub, Problem, fresh_problems, hub};

/// More than this many lines are counted, not listed.
const MOST: usize = 200;

struct Request {
    dir: String,
    path: Option<String>,
    reply: oneshot::Sender<Result<String, String>>,
}

struct Host(mpsc::UnboundedSender<Request>);

impl DiagnosticsHost for Host {
    fn diagnostics(&self, dir: String, path: Option<String>) -> DiagnosticsFuture {
        let (reply, answer) = oneshot::channel();
        let sent = self.0.unbounded_send(Request { dir, path, reply });
        Box::pin(async move {
            sent.map_err(|_| "DCC is closing".to_string())?;
            answer.await.map_err(|_| "DCC is closing".to_string())?
        })
    }
}

/// The hub's door for agents: this Mac's (registered with the server) and
/// a machine's, whose questions come on its stream (`remote`).
static AGENTS: std::sync::OnceLock<Arc<Host>> = std::sync::OnceLock::new();

/// The report for a checkout, from any thread (a machine's agent asking).
pub(super) fn ask_blocking(dir: String, path: Option<String>) -> Result<String, String> {
    let host = AGENTS.get().ok_or("The DCC editor is not ready.")?;
    futures::executor::block_on(host.diagnostics(dir, path))
}

/// The agents' `dcc_diagnostics` reaches the hub from here on.
pub fn serve_agents(cx: &mut App) {
    if cfg!(test) {
        return;
    }
    let (requests, mut received) = mpsc::unbounded();
    let host = Arc::new(Host(requests));
    let _ = AGENTS.set(host.clone());
    dcc_server::diagnostics_tool::register_diagnostics_host(host);
    cx.spawn(async move |cx| {
        while let Some(request) = received.next().await {
            let hub = cx.update(|cx| hub(cx).downgrade());
            cx.spawn(async move |cx| {
                let answer = answer(hub, &request.dir, request.path.as_deref(), cx).await;
                let _ = request.reply.send(answer);
            })
            .detach();
        }
    })
    .detach();
}

async fn answer(
    hub: WeakEntity<LspHub>,
    dir: &str,
    path: Option<&str>,
    cx: &mut AsyncApp,
) -> Result<String, String> {
    let closing = || "DCC is closing".to_string();
    let roots = hub
        .update(cx, |hub, _| hub.roots_at(dir))
        .map_err(|_| closing())?;
    if roots.is_empty() {
        return Ok("No language server of the DCC editor runs for this checkout. DCC starts one only when the person opens a file of that language in its editor; ask them to, or run the project's own checker (tsc, cargo check).".into());
    }
    let mut sections = Vec::new();
    for root in roots {
        let problems = fresh_problems(hub.clone(), root.clone(), cx)
            .await
            .ok_or_else(closing)?;
        let (servers, files) = hub
            .update(cx, |hub, _| hub.checked(&root))
            .map_err(|_| closing())?;
        sections.push(report(dir, &root, path, &problems, &servers, files));
    }
    Ok(sections.join("\n\n"))
}

/// A problem's file as the agent names it: relative to its own folder.
fn shown_path(dir: &str, root: &str, path: &str) -> String {
    let full = format!("{}/{path}", root.trim_end_matches('/'));
    let dir = dir.trim_end_matches('/');
    full.strip_prefix(dir)
        .and_then(|rest| rest.strip_prefix('/'))
        .map(str::to_string)
        .unwrap_or(full)
}

fn severity(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Information => "info",
        Severity::Hint => "hint",
    }
}

fn plural(count: usize, one: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {one}s")
    }
}

/// One checkout's answer: a count line, then `path:line:column severity
/// code: message` per problem.
pub fn report(
    dir: &str,
    root: &str,
    path: Option<&str>,
    problems: &[Problem],
    servers: &[String],
    files: usize,
) -> String {
    let lines: Vec<String> = problems
        .iter()
        .map(|problem| (shown_path(dir, root, &problem.path), problem))
        .filter(|(shown, _)| path.is_none_or(|path| shown == path))
        .map(|(shown, problem)| {
            let diagnostic = &problem.diagnostic;
            let code = diagnostic
                .code_label()
                .map(|code| format!(" {code}"))
                .unwrap_or_default();
            format!(
                "{shown}:{}:{} {}{code}: {}",
                diagnostic.range.start.line + 1,
                diagnostic.range.start.character + 1,
                severity(diagnostic.severity),
                diagnostic.message.trim().replace('\n', " "),
            )
        })
        .collect();
    let errors = lines.iter().filter(|line| line.contains(" error")).count();
    let others = lines.len() - errors;
    let what = format!(
        "{}; {} open in the editor",
        servers.join(", "),
        plural(files, "file")
    );
    let scope = path.map(|path| format!(" in {path}")).unwrap_or_default();
    if lines.is_empty() {
        return format!("No errors or warnings{scope} ({what}).");
    }
    let mut out = format!(
        "{}, {}{scope} ({what}):",
        plural(errors, "error"),
        plural(others, "warning")
    );
    for line in lines.iter().take(MOST) {
        out.push('\n');
        out.push_str(line);
    }
    if lines.len() > MOST {
        out.push_str(&format!("\n…and {} more.", lines.len() - MOST));
    }
    out
}

#[cfg(test)]
mod tests {
    use dcc_infra::lsp::{Diagnostic, Encoding, Language, Position, Range};

    use super::*;

    fn problem(path: &str, line: u32, severity: Severity, message: &str) -> Problem {
        let at = Position { line, character: 4 };
        Problem {
            path: path.into(),
            language: Language::TypeScript,
            encoding: Encoding::Utf16,
            diagnostic: Diagnostic {
                range: Range { start: at, end: at },
                severity,
                message: message.into(),
                code: Some("2322".into()),
                source: Some("ts".into()),
            },
        }
    }

    #[test]
    fn the_report_lists_each_problem_from_the_agents_folder() {
        let problems = [
            problem(
                "web/src/billing.ts",
                38,
                Severity::Error,
                "Type 'string' is not\nassignable.",
            ),
            problem("web/src/a.ts", 2, Severity::Warning, "Unused."),
        ];
        let servers = ["vtsls".to_string()];
        let text = report("/w/app/web", "/w/app", None, &problems, &servers, 2);
        assert_eq!(
            text,
            "1 error, 1 warning (vtsls; 2 files open in the editor):\n\
             src/billing.ts:39:5 error ts2322: Type 'string' is not assignable.\n\
             src/a.ts:3:5 warning ts2322: Unused."
        );
        let one = report(
            "/w/app/web",
            "/w/app",
            Some("src/a.ts"),
            &problems,
            &servers,
            2,
        );
        assert!(one.starts_with("0 errors, 1 warning in src/a.ts"));
        let none = report("/w/app", "/w/app", Some("b.ts"), &problems, &servers, 1);
        assert_eq!(
            none,
            "No errors or warnings in b.ts (vtsls; 1 file open in the editor)."
        );
    }
}
