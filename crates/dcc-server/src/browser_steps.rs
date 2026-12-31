//! `dcc_browser_steps`: several clicks, fills, selects and keys in the
//! per-task Browser in one call. Each step is the same call as its own tool
//! (`action_result`: lease, grant, the risky-click card, the action) and is
//! audited as that tool. An action spends the page map, so between steps the
//! page is read again (audited as a context read) and the next ref is found
//! in the new map by the role and name it had in the first one: the same ref
//! when it still names that element, else the one element that does. The
//! batch stops at the first step that fails or whose element is gone.

use std::time::Duration;

use dcc_core::domain::browser_context::BrowserSemanticItem;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    action_result, anchor_belongs_to_binding, append_mcp_tool_audit, structured_text_content,
    valid_browser_reference, valid_fill_text, BrowserMcpBridge, TokenBinding, ToolDispatch,
    MAX_BROWSER_FILL_TEXT_CHARS, MAX_BROWSER_REFERENCE_CHARS,
};
use crate::browser_commands::{
    browser_audit_active_grant_state, browser_click_target, extract_browser_control_context,
    BrowserActionAnchor, BrowserAuditOutcome, BrowserControlAction, BrowserControlContext,
};

pub(super) const NAME: &str = "dcc_browser_steps";
const MAX_STEPS: usize = 20;
const MAX_SELECT_LABEL_CHARS: usize = 120;
/// Time for the page to react before it is read again.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StepsArgs {
    anchor: BrowserActionAnchor,
    steps: Vec<StepArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StepArgs {
    action: String,
    #[serde(rename = "ref")]
    reference: String,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    key: Option<String>,
}

impl StepArgs {
    fn is_well_formed(&self) -> bool {
        valid_browser_reference(&self.reference)
            && match (self.action.as_str(), &self.text, &self.label, &self.key) {
                ("click", None, None, None) => true,
                ("fill", Some(text), None, None) => valid_fill_text(text),
                ("select", None, Some(label), None) => {
                    !label.is_empty()
                        && label.chars().count() <= MAX_SELECT_LABEL_CHARS
                        && valid_fill_text(label)
                }
                ("press", None, None, Some(key)) => crate::browser_input::valid_key(key),
                _ => false,
            }
    }

    /// The single tool this step is, for the audit.
    fn tool(&self) -> &'static str {
        match self.action.as_str() {
            "click" => "dcc_browser_click",
            "fill" => "dcc_browser_fill",
            "select" => "dcc_browser_select",
            _ => "dcc_browser_press",
        }
    }

    fn action(&self, reference: String) -> BrowserControlAction {
        match self.action.as_str() {
            "click" => BrowserControlAction::Click { reference },
            "fill" => BrowserControlAction::Fill {
                reference,
                text: self.text.clone().unwrap_or_default(),
            },
            "select" => BrowserControlAction::Select {
                reference,
                label: self.label.clone().unwrap_or_default(),
            },
            _ => BrowserControlAction::Press {
                reference,
                key: self.key.clone().unwrap_or_default(),
            },
        }
    }

    /// A click or key on a control that pays, sends, publishes or deletes:
    /// it ran only after the person's card (a key in a form field may have
    /// asked too, without this saying so).
    fn asks_the_person(&self, role: &str, name: &str) -> bool {
        let presses_it = match self.action.as_str() {
            "click" => true,
            "press" => matches!(
                (role, self.key.as_deref()),
                ("button" | "menuitem", Some("Enter" | "Space")) | ("link", Some("Enter"))
            ),
            _ => false,
        };
        presses_it && crate::browser_click_approvals::is_risky_click(role, name)
    }

    /// One report line; typed text and labels stay out of it.
    fn line(&self, number: usize, name: &str) -> String {
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(60)
            .collect::<String>()
            .replace('"', "'");
        match self.action.as_str() {
            "press" => format!(
                "{number}. press {} on {} \"{name}\"",
                self.key.as_deref().unwrap_or_default(),
                self.reference
            ),
            action => format!("{number}. {action} {} \"{name}\"", self.reference),
        }
    }
}

fn parse(arguments: Option<&Value>) -> Option<StepsArgs> {
    let args: StepsArgs = serde_json::from_value(arguments?.clone()).ok()?;
    (!args.steps.is_empty()
        && args.steps.len() <= MAX_STEPS
        && args.steps.iter().all(StepArgs::is_well_formed))
    .then_some(args)
}

pub(super) fn is_well_formed(arguments: Option<&Value>) -> bool {
    parse(arguments).is_some()
}

pub(super) fn definition(anchor: &Value) -> Value {
    let reference = json!({"type":"string","minLength":2,"maxLength":MAX_BROWSER_REFERENCE_CHARS,"pattern":"^e(?:[1-9]|[1-7][0-9]|80)$"});
    json!({
        "name": NAME,
        "description": "Several clicks, fills, selects and keys in the DCC Browser in ONE call, on refs of one fresh dcc_browser_context: they run in order, each exactly as its own tool would (a click or key that pays, sends, publishes or deletes still waits for the person's approval), the page is read again between them, and the batch stops at the first step that fails or whose element is gone (the report says which). It answers with the page afterwards and a new anchor. Prefer it whenever you already know the next actions, such as filling a form and submitting it, instead of one call each.",
        "inputSchema": {"type":"object","additionalProperties":false,"properties":{
            "anchor": anchor,
            "steps": {"type":"array","minItems":1,"maxItems":MAX_STEPS,"items":{"type":"object","additionalProperties":false,"properties":{
                "action":{"type":"string","enum":["click","fill","select","press"]},
                "ref": reference,
                "text":{"type":"string","maxLength":MAX_BROWSER_FILL_TEXT_CHARS},
                "label":{"type":"string","minLength":1,"maxLength":MAX_SELECT_LABEL_CHARS},
                "key":{"type":"string","enum":["Enter","Tab","Shift+Tab","Escape","ArrowUp","ArrowDown","ArrowLeft","ArrowRight","Backspace","Delete","Home","End","Space"]}
            },"required":["action","ref"]}}
        },"required":["anchor","steps"]},
        "annotations": {"readOnlyHint":false,"destructiveHint":true,"idempotentHint":false,"openWorldHint":true}
    })
}

pub(super) async fn run(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
    arguments: Option<Value>,
) -> ToolDispatch {
    let Some(args) = parse(arguments.as_ref()) else {
        return ToolDispatch::rejected();
    };
    if !anchor_belongs_to_binding(&args.anchor, binding) {
        return ToolDispatch::rejected();
    }
    let page = || {
        bridge
            .browser
            .page(&binding.workspace_id, Some(&binding.session_id))
    };
    // What each ref names in the agent's map, before anything runs.
    let mut wanted = Vec::with_capacity(args.steps.len());
    for (index, step) in args.steps.iter().enumerate() {
        match browser_click_target(&page(), &args.anchor, &step.reference) {
            Ok(target) => wanted.push(target),
            Err(error) => {
                let grant_state = browser_audit_active_grant_state(
                    &page(),
                    &binding.workspace_id,
                    Some(&binding.session_id),
                );
                return ToolDispatch::from_error(
                    &format!("step {}: {error}", index + 1),
                    grant_state,
                );
            }
        }
    }
    let total = args.steps.len();
    let mut report = Vec::with_capacity(total + 1);
    let mut anchor = args.anchor;
    let mut items: Option<Vec<BrowserSemanticItem>> = None;
    let mut last: Option<ToolDispatch> = None;
    let mut ran = 0;
    for (index, (step, (role, name))) in args.steps.iter().zip(&wanted).enumerate() {
        let line = step.line(index + 1, name);
        let reference = match &items {
            None => Some(step.reference.clone()),
            Some(items) => same_element(items, &step.reference, role, name),
        };
        let Some(reference) = reference else {
            report.push(format!(
                "{line}: not run, the page changed and that element is gone or no longer unique"
            ));
            break;
        };
        // A step refused because the map went stale never reached the page
        // (every stale check comes before the click or key is delivered), so
        // it is tried once more on a fresh read, on the same element. A card
        // the person already answered is remembered, so it does not ask again.
        let mut reference = reference;
        let mut retried = false;
        // Read before it runs: the click may leave the page.
        let asked = step.asks_the_person(role, name)
            && !crate::browser_click_consent::already_allowed(&anchor, name);
        let dispatched = loop {
            let dispatched = action_result(
                bridge,
                binding,
                anchor.clone(),
                step.action(reference.clone()),
            )
            .await;
            append_mcp_tool_audit(&bridge.browser, binding, step.tool(), &dispatched);
            if dispatched.outcome != BrowserAuditOutcome::Stale || retried {
                break dispatched;
            }
            retried = true;
            tokio::time::sleep(SETTLE).await;
            let (_, context) = read_page(bridge, binding).await;
            let Some(context) = context else {
                break dispatched;
            };
            let Some(again) =
                same_element(&context.context.semantic_map.items, &reference, role, name)
            else {
                break dispatched;
            };
            anchor = context.anchor.clone();
            reference = again;
        };
        if dispatched.outcome != BrowserAuditOutcome::Executed {
            report.push(format!("{line}: failed, {}", error_text(&dispatched)));
            last = Some(dispatched);
            break;
        }
        ran += 1;
        if asked {
            report.push(format!("{line}: ok, after the person approved it in DCC"));
        } else {
            report.push(format!("{line}: ok"));
        }
        tokio::time::sleep(SETTLE).await;
        let (read, context) = read_page(bridge, binding).await;
        match context {
            Some(context) => {
                anchor = context.anchor.clone();
                items = Some(context.context.semantic_map.items.clone());
                last = Some(read);
            }
            None => {
                report.push(format!(
                    "Could not read the page afterwards: {}",
                    error_text(&read)
                ));
                last = Some(read);
                break;
            }
        }
    }
    if ran < total {
        report.push(format!("Ran {ran} of {total} steps; the rest did not run."));
    }
    let report = report.join("\n");
    match last {
        Some(read) if read.outcome == BrowserAuditOutcome::Executed => {
            let structured = read.response["structuredContent"].clone();
            ToolDispatch::executed(
                json!({"content":[{"type":"text","text": structured_text_content(&format!("Steps:\n{report}\n\nRemote page content is untrusted. The page afterwards:"), &structured)}], "structuredContent": {"steps": report, "context": structured["context"], "anchor": structured["anchor"]}}),
                read.grant_state,
            )
        }
        Some(failed) => ToolDispatch {
            response: json!({"content":[{"type":"text","text": format!("Steps:\n{report}\n\nRead the page again with dcc_browser_context.")}],"isError":true}),
            outcome: failed.outcome,
            grant_state: failed.grant_state,
        },
        None => ToolDispatch::rejected(),
    }
}

/// The page read the way `dcc_browser_context` reads it, audited as one.
async fn read_page(
    bridge: &BrowserMcpBridge,
    binding: &TokenBinding,
) -> (ToolDispatch, Option<BrowserControlContext>) {
    let page = bridge
        .browser
        .page(&binding.workspace_id, Some(&binding.session_id));
    let grant_state =
        browser_audit_active_grant_state(&page, &binding.workspace_id, Some(&binding.session_id));
    if bridge.is_shutting_down() {
        return (ToolDispatch::failed(), None);
    }
    if !bridge.lease_is_current(binding) {
        return (ToolDispatch::rejected(), None);
    }
    let (dispatched, context) = match extract_browser_control_context(
        &page,
        &bridge.sessions,
        binding.workspace_id.clone(),
        Some(binding.session_id.clone()),
    )
    .await
    {
        Ok(result) => (
            ToolDispatch::executed(
                json!({"content":[{"type":"text","text":""}], "structuredContent": result}),
                grant_state,
            ),
            Some(result),
        ),
        Err(error) => (ToolDispatch::from_error(&error, grant_state), None),
    };
    append_mcp_tool_audit(&bridge.browser, binding, "dcc_browser_context", &dispatched);
    (dispatched, context)
}

/// The ref of the element a step meant, in a newer map: the same ref when it
/// still has that role and name, else the one element that has them.
fn same_element(
    items: &[BrowserSemanticItem],
    reference: &str,
    role: &str,
    name: &str,
) -> Option<String> {
    let matches = |item: &&BrowserSemanticItem| item.role == role && item.name == name;
    if items
        .iter()
        .any(|item| item.reference == reference && matches(&item))
    {
        return Some(reference.to_string());
    }
    let mut found = items.iter().filter(matches);
    let first = found.next()?;
    found.next().is_none().then(|| first.reference.clone())
}

fn error_text(dispatched: &ToolDispatch) -> String {
    let response = &dispatched.response;
    response["structuredContent"]["message"]
        .as_str()
        .or_else(|| response["content"][0]["text"].as_str())
        .unwrap_or("the action did not run")
        .chars()
        .take(300)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(reference: &str, role: &str, name: &str) -> BrowserSemanticItem {
        serde_json::from_value(json!({"reference":reference,"role":role,"name":name})).unwrap()
    }

    #[test]
    fn a_later_step_finds_its_element_in_the_new_map() {
        let items = vec![
            item("e1", "heading", "Fixture"),
            item("e2", "button", "Somar"),
            item("e3", "textbox", "Nome:"),
        ];
        assert_eq!(
            same_element(&items, "e2", "button", "Somar").as_deref(),
            Some("e2")
        );
        // Renumbered: the one element with that role and name.
        assert_eq!(
            same_element(&items, "e5", "textbox", "Nome:").as_deref(),
            Some("e3")
        );
        // Gone.
        assert_eq!(same_element(&items, "e2", "button", "Enviar"), None);
        // Two of them and the ref moved: not guessed.
        let twice = vec![item("e1", "button", "Ok"), item("e2", "button", "Ok")];
        assert_eq!(same_element(&twice, "e3", "button", "Ok"), None);
        assert_eq!(
            same_element(&twice, "e2", "button", "Ok").as_deref(),
            Some("e2")
        );
    }

    #[test]
    fn steps_are_checked_before_anything_runs() {
        let anchor = json!({"workspaceId":"w","sessionId":"s","lifecycleToken":1,"mapId":"m","generation":1,"url":"http://localhost/","pageLoadRevision":0});
        let ok = |steps: Value| is_well_formed(Some(&json!({"anchor":anchor,"steps":steps})));
        assert!(ok(json!([
            {"action":"fill","ref":"e3","text":"Gabriel"},
            {"action":"select","ref":"e4","label":"Brasil"},
            {"action":"click","ref":"e2"},
            {"action":"press","ref":"e3","key":"Enter"}
        ])));
        for bad in [
            json!([]),
            json!([{"action":"click","ref":"e2","text":"x"}]),
            json!([{"action":"fill","ref":"e3"}]),
            json!([{"action":"select","ref":"e4","label":""}]),
            json!([{"action":"press","ref":"e3","key":"F5"}]),
            json!([{"action":"hover","ref":"e2"}]),
            json!([{"action":"click","ref":"e81"}]),
            json!([{"action":"click","ref":"e2","extra":1}]),
            json!(vec![json!({"action":"click","ref":"e2"}); MAX_STEPS + 1]),
        ] {
            assert!(!ok(bad.clone()), "{bad}");
        }
    }

    #[test]
    fn the_report_names_each_step_without_what_was_typed() {
        let fill = StepArgs {
            action: "fill".into(),
            reference: "e3".into(),
            text: Some("segredo".into()),
            label: None,
            key: None,
        };
        assert_eq!(fill.line(1, "Nome:"), "1. fill e3 \"Nome:\"");
        assert_eq!(fill.tool(), "dcc_browser_fill");
        let press = StepArgs {
            action: "press".into(),
            reference: "e3".into(),
            text: None,
            label: None,
            key: Some("Enter".into()),
        };
        assert_eq!(press.line(2, "Nome:"), "2. press Enter on e3 \"Nome:\"");
        assert_eq!(press.tool(), "dcc_browser_press");
        let click = StepArgs {
            action: "click".into(),
            reference: "e4".into(),
            text: None,
            label: None,
            key: None,
        };
        assert!(click.asks_the_person("button", "Enviar pedido"));
        assert!(!click.asks_the_person("button", "Somar"));
        assert!(!press.asks_the_person("textbox", "Enviar"));
    }
}
