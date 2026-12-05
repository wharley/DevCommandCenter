use super::*;
use std::cell::{Cell, RefCell};
use std::process::Command;

struct FakeHost {
    dir: PathBuf,
    running: bool,
    woke: Cell<usize>,
    posts: RefCell<Vec<(String, Value)>>,
}

impl FakeHost {
    fn new(dir: &Path, running: bool) -> Self {
        Self {
            dir: dir.to_path_buf(),
            running,
            woke: Cell::new(0),
            posts: RefCell::new(Vec::new()),
        }
    }
    fn posted(&self, path: &str) -> Vec<Value> {
        self.posts
            .borrow()
            .iter()
            .filter(|(sent, _)| sent == path)
            .map(|(_, body)| body.clone())
            .collect()
    }
}

impl HookHost for FakeHost {
    fn db_path(&self) -> PathBuf {
        self.dir.join("none.sqlite")
    }
    fn state_dir(&self) -> PathBuf {
        self.dir.join("turns")
    }
    fn backend_running(&self) -> bool {
        self.running
    }
    fn post(&self, path: &str, body: &Value) -> Option<Value> {
        self.posts
            .borrow_mut()
            .push((path.to_string(), body.clone()));
        Some(match path {
            "/api/v1/plugin/memory/recall" => json!({ "hits": [
                { "title": "Discounts", "snippet": "The <mark>discount</mark> <mark>cap</mark> is 50%.", "sessionId": "old" },
                { "title": "Chat", "snippet": "<mark>raise</mark> it later", "sessionId": "old" },
                { "title": "Mine", "snippet": "the <mark>discount</mark> <mark>cap</mark>", "sessionId": "s1" }
            ]}),
            _ => json!({ "kept": 2 }),
        })
    }
    fn wake(&self) {
        self.woke.set(self.woke.get() + 1);
    }
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project whose rule asks for a test with every change under `src/`.
fn shop() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap().join("shop");
    std::fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    write(
        &root,
        ".devcommandcenter/rules/testes.md",
        "---\ntitle: Testes junto\nwhen-changed: src/**\nrequires-changed: **/*.test.*\n---\nToda mudança vem com teste.\n",
    );
    write(&root, "src/cart.ts", "export const a = 1;\n");
    write(&root, "src/tax.ts", "export const t = 1;\n");
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "init"]);
    // Welcomed already: the tests below are about the rest of each hook.
    write(dir.path(), "turns/welcomed/shop.json", "2026-12-04");
    (dir, root)
}

fn event(name: &str, root: &Path, extra: Value) -> Value {
    let mut input = json!({
        "hook_event_name": name,
        "session_id": "s1",
        "cwd": root.to_string_lossy(),
    });
    for (key, value) in extra.as_object().unwrap() {
        input[key] = value.clone();
    }
    input
}

fn context_of(output: &Value) -> &str {
    output["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap()
}

#[test]
fn a_session_starts_with_the_rules_and_wakes_dcc() {
    let (dir, root) = shop();
    let host = FakeHost::new(dir.path(), false);
    let output = handle(&event("SessionStart", &root, json!({})), &host).unwrap();
    assert_eq!(
        output["hookSpecificOutput"]["hookEventName"],
        "SessionStart"
    );
    let text = context_of(&output);
    assert!(text.contains("project `shop`"), "{text}");
    assert!(output.get("systemMessage").is_none());
    assert!(text.contains("checks the project rules"), "{text}");
    assert!(text.contains("### Testes junto"), "{text}");
    assert_eq!(host.woke.get(), 1);

    write(&root, "CLAUDE.md", &format!("{RULES_BLOCK_START}\nrules\n"));
    let output = handle(&event("SessionStart", &root, json!({})), &host).unwrap();
    assert!(!context_of(&output).contains("### Testes junto"));
}

#[test]
fn a_session_asks_for_what_the_person_did_here_before() {
    let (dir, root) = shop();
    let down = FakeHost::new(dir.path(), false);
    handle(&event("SessionStart", &root, json!({})), &down);
    assert!(down.posts.borrow().is_empty());

    let up = FakeHost::new(dir.path(), true);
    handle(&event("SessionStart", &root, json!({})), &up);
    let asked = up.posted("/api/v1/plugin/memory/import");
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["projectId"], "shop");
    assert_eq!(asked[0]["checkout"], root.to_string_lossy().as_ref());
    assert_eq!(asked[0]["sessionId"], "s1");
}

#[test]
fn a_session_gets_the_teams_decisions_and_puts_them_in_the_memory() {
    let (dir, root) = shop();
    let up = FakeHost::new(dir.path(), true);
    let output = handle(&event("SessionStart", &root, json!({})), &up).unwrap();
    assert!(!context_of(&output).contains("Team decisions"));
    // Asked even with none: a decision whose file is gone leaves the memory.
    assert_eq!(up.posted("/api/v1/plugin/memory/decisions").len(), 1);

    write(
        &root,
        ".devcommandcenter/decisions/precos.md",
        "---\ntitle: Preços em centavos\ndate: 2026-12-04\n---\nPreço em centavos. Arredonda no checkout.\n",
    );
    let output = handle(&event("SessionStart", &root, json!({})), &up).unwrap();
    let text = context_of(&output);
    assert!(text.contains("## Team decisions (1 in"), "{text}");
    assert!(
        text.contains("**Preços em centavos** (2026-12-04): Preço em centavos. `precos.md`"),
        "{text}"
    );
    let sent = up.posted("/api/v1/plugin/memory/decisions");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["projectId"], "shop");
    assert_eq!(sent[1]["checkout"], root.to_string_lossy().as_ref());
}

#[test]
fn the_first_prompt_in_a_project_asks_the_agent_to_say_dcc_is_on() {
    let (dir, root) = shop();
    std::fs::remove_file(dir.path().join("turns/welcomed/shop.json")).unwrap();
    let down = FakeHost::new(dir.path(), false);
    let hello = event("UserPromptSubmit", &root, json!({ "prompt": "oi" }));
    let output = handle(&hello, &down).unwrap();
    let text = context_of(&output);
    assert!(
        text.starts_with("This is the first prompt with Dev Command Center"),
        "{text}"
    );
    assert!(text.contains("project `shop`"), "{text}");
    assert!(
        text.contains("1 project rule(s), 1 checked when each turn ends"),
        "{text}"
    );
    assert!(handle(&hello, &down).is_none(), "once per project");
}

#[test]
fn a_prompt_brings_the_memory_when_dcc_is_up_and_wakes_it_when_not() {
    let (dir, root) = shop();
    let down = FakeHost::new(dir.path(), false);
    let prompt = event(
        "UserPromptSubmit",
        &root,
        json!({ "prompt": "raise the discount cap" }),
    );
    assert!(handle(&prompt, &down).is_none());
    assert_eq!(down.woke.get(), 1);
    assert!(down.posts.borrow().is_empty());
    assert!(plugin_turns::load(&down.state_dir(), "s1").is_some());

    let up = FakeHost::new(dir.path(), true);
    let output = handle(&prompt, &up).unwrap();
    let text = context_of(&output);
    assert!(
        text.starts_with("Historical evidence recovered from DCC ai-memory."),
        "{text}"
    );
    assert!(
        text.contains("[1] Discounts\nThe discount cap is 50%."),
        "{text}"
    );
    assert!(!text.contains("Chat") && !text.contains("Mine"), "{text}");
    let sent = up.posted("/api/v1/plugin/memory/recall");
    assert_eq!(sent[0]["projectId"], "shop");
    assert_eq!(sent[0]["query"], "raise the discount cap");
}

#[test]
fn the_turn_is_sent_back_once_then_the_person_is_told() {
    let (dir, root) = shop();
    let host = FakeHost::new(dir.path(), true);
    // Changed by the person before the turn: not the turn's.
    write(&root, "src/tax.ts", "export const t = 2;\n");
    handle(
        &event(
            "UserPromptSubmit",
            &root,
            json!({ "prompt": "fix the cart" }),
        ),
        &host,
    );
    write(&root, "src/cart.ts", "export const a = 2;\n");

    let stop = |continued: bool| {
        event(
            "Stop",
            &root,
            json!({ "stop_hook_active": continued, "last_assistant_message": "Fixed." }),
        )
    };
    let first = handle(&stop(false), &host).unwrap();
    assert_eq!(first["decision"], "block");
    let reason = first["reason"].as_str().unwrap();
    assert!(reason.contains("\"Testes junto\""), "{reason}");
    assert!(reason.contains("`src/cart.ts`"), "{reason}");
    assert!(!reason.contains("tax.ts"), "{reason}");
    assert!(host.posted("/api/v1/plugin/memory/turn").is_empty());

    let second = handle(&stop(true), &host).unwrap();
    let message = second["systemMessage"].as_str().unwrap();
    assert!(
        message.contains("ainda não cumprida: \"Testes junto\""),
        "{message}"
    );
    let kept = host.posted("/api/v1/plugin/memory/turn");
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0]["prompt"], "fix the cart");
    assert_eq!(kept[0]["response"], "Fixed.");
    assert_eq!(kept[0]["agent"], "claude-code");

    // What happened is kept for `dcc_status`.
    let project = folder_project(&root, &host.db_path()).project_id;
    let kinds: Vec<String> = crate::plugin_activity::read(&host.state_dir(), &project)
        .iter()
        .map(|line| line["kind"].as_str().unwrap_or("").to_string())
        .collect();
    assert_eq!(kinds, vec!["rule-returned", "turn-kept", "rule-told"]);
}

#[test]
fn a_turn_that_meets_the_rules_is_only_kept() {
    let (dir, root) = shop();
    let host = FakeHost::new(dir.path(), true);
    let codex = json!({ "prompt": "fix the cart", "turn_id": "t-9" });
    handle(&event("UserPromptSubmit", &root, codex), &host);
    write(&root, "src/cart.ts", "export const a = 2;\n");
    write(&root, "src/cart.test.ts", "test('a', () => {});\n");
    let stop = event(
        "Stop",
        &root,
        json!({ "turn_id": "t-9", "stop_hook_active": false }),
    );
    assert!(handle(&stop, &host).is_none());
    let kept = host.posted("/api/v1/plugin/memory/turn");
    assert_eq!(kept[0]["agent"], "codex");
}

#[test]
fn without_a_picture_of_the_turn_nothing_is_checked() {
    let (dir, root) = shop();
    let host = FakeHost::new(dir.path(), true);
    write(&root, "src/cart.ts", "export const a = 2;\n");
    assert!(handle(&event("Stop", &root, json!({})), &host).is_none());
    assert!(handle(&event("PreToolUse", &root, json!({})), &host).is_none());
}
