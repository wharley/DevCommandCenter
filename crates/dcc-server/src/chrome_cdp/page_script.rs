//! The script that finds one element of a context map again in a person's
//! browser page, checks it is still what the map said, and prepares a
//! trusted action on it (its point for a click, focus and a selection for
//! typing). It never clicks or types itself: input goes as DevTools events.
//!
//! The matching half is the per-task Browser's (`browser_element_action_script`
//! in `browser_commands.rs`), copied rather than shared so the Browser stays
//! untouched; keep the two in step when that matching changes.

use dcc_core::domain::browser_context::{
    BrowserSemanticTargetRecord, MAX_BROWSER_SEMANTIC_ANCESTORS,
    MAX_BROWSER_SEMANTIC_DESTINATION_CHARS, MAX_BROWSER_SEMANTIC_NAME_CHARS,
    MAX_BROWSER_SEMANTIC_NAME_TEXT_NODES, MAX_BROWSER_SEMANTIC_SCAN_NODES,
};
use dcc_core::domain::browser_page_js::{looks_clickable_script, HOLDS_TYPED_SCRIPT};

/// What the script prepares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementMode {
    /// Scroll it into view and answer its center, after a hit test.
    Point,
    /// The submit button an Enter in this field would press.
    Submitter,
    Focus,
    /// Choose the `<select>` option labelled with the text.
    Select,
    /// Focus a text field and select its content.
    PrepareFill,
    /// The field's current text.
    Value,
}

impl ElementMode {
    fn name(self) -> &'static str {
        match self {
            Self::Point => "point",
            Self::Submitter => "submitter",
            Self::Focus => "focus",
            Self::Select => "select",
            Self::PrepareFill => "prepare_fill",
            Self::Value => "value",
        }
    }
}

pub fn element_script(
    target: &BrowserSemanticTargetRecord,
    mode: ElementMode,
    text: &str,
    expected_url: &str,
    expected_document_identity: f64,
) -> Result<String, String> {
    let target_json =
        serde_json::to_string(target).map_err(|_| "page target is invalid".to_string())?;
    let text_json = serde_json::to_string(text).map_err(|_| "text is invalid".to_string())?;
    let url_json =
        serde_json::to_string(expected_url).map_err(|_| "page URL is invalid".to_string())?;
    if !expected_document_identity.is_finite() || expected_document_identity <= 0.0 {
        return Err("page document identity is unavailable".to_string());
    }
    let mode = mode.name();
    let looks_clickable = looks_clickable_script();
    Ok(format!(
        r#"(() => {{
  try {{
  const expected = {target_json};
  const mode = {mode:?};
  const fillText = {text_json};
  const expectedUrl = {url_json};
  const expectedDocumentIdentity = {expected_document_identity};
  const maxAncestors = {MAX_BROWSER_SEMANTIC_ANCESTORS};
  const maxNameChars = {MAX_BROWSER_SEMANTIC_NAME_CHARS};
  const maxDestinationChars = {MAX_BROWSER_SEMANTIC_DESTINATION_CHARS};
  const maxScanNodes = {MAX_BROWSER_SEMANTIC_SCAN_NODES};
  const clean = (value, max = maxNameChars) => String(value ?? "").slice(0, Math.max(max * 4, max))
    .replace(/[\u0000-\u001f\u007f-\u009f]/g, " ").replace(/\s+/g, " ").trim().slice(0, max);
  const result = (ok, reason) => ({{ ok, reason }});
  if (window.location.href !== expectedUrl) return result(false, "stale");
  if (!Number.isFinite(performance.timeOrigin) || performance.timeOrigin !== expectedDocumentIdentity) return result(false, "stale");
  const isVisible = (element) => {{
    let node = element;
    for (let depth = 0; node && depth < maxAncestors; depth += 1, node = node.parentElement) {{
      if (node.hidden || node.inert || node.getAttribute("aria-hidden") === "true") return false;
      const style = window.getComputedStyle(node);
      if (style.display === "none" || style.visibility === "hidden" || Number.parseFloat(style.opacity) === 0) return false;
    }}
    if (node) return false;
    const rect = element.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0 && rect.right > 0 && rect.bottom > 0
      && rect.left < window.innerWidth && rect.top < window.innerHeight;
  }};
  const boundedText = (root) => {{
    if (!root) return "";
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const parts = [];
    let seen = 0;
      let node;
      while (seen < {MAX_BROWSER_SEMANTIC_NAME_TEXT_NODES} && (node = walker.nextNode())) {{
        seen += 1;
        let parent = node.parentElement;
        let safe = true;
        let reachedBody = false;
        for (let depth = 0; parent && depth < maxAncestors; depth += 1, parent = parent.parentElement) {{
          const tag = parent.tagName.toLowerCase();
          if (["input", "textarea", "select", "option"].includes(tag) || parent.isContentEditable) {{ safe = false; break; }}
          if (parent === document.body) {{ reachedBody = true; break; }}
        }}
        if (!reachedBody) safe = false;
        if (safe && node.parentElement && isVisible(node.parentElement)) parts.push(clean(node.data));
    }}
    return clean(parts.join(" "));
  }};
  const accessibleName = (element) => {{
    const ariaLabel = clean(element.getAttribute("aria-label"));
    if (ariaLabel) return ariaLabel;
    const labelledBy = (element.getAttribute("aria-labelledby") || "").trim().split(/\s+/).filter(Boolean).slice(0, 4)
      .map((id) => document.getElementById(id))
      .filter((label) => label && label !== element && isVisible(label))
      .map((label) => boundedText(label))
      .filter(Boolean).join(" ");
    if (labelledBy) return clean(labelledBy);
    const labels = "labels" in element && element.labels ? Array.from(element.labels).slice(0, 3) : [];
    const associated = labels.map((label) => boundedText(label)).filter(Boolean).join(" ");
    if (associated) return clean(associated);
    const alt = clean(element.getAttribute("alt"));
    if (alt) return alt;
    const title = clean(element.getAttribute("title"));
    if (title) return title;
    const placeholder = clean(element.getAttribute("placeholder"));
    if (placeholder) return placeholder;
    if (element.isContentEditable || ["input", "textarea", "select"].includes(element.tagName.toLowerCase())) return "";
    return boundedText(element);
  }};
  const canonicalRole = (element) => {{
    const tag = element.tagName.toLowerCase();
    const explicit = (element.getAttribute("role") || "").toLowerCase();
    const inputType = tag === "input" ? (element.getAttribute("type") || "text").toLowerCase() : "";
    if (tag === "input" && ["hidden", "password"].includes(inputType)) return null;
    if (/^h[1-6]$/.test(tag)) return "heading";
    if (explicit === "heading") return "heading";
    if (tag === "button" || explicit === "button") return "button";
    if ((tag === "a" && element.hasAttribute("href")) || explicit === "link") return "link";
    if (tag === "textarea" || element.isContentEditable || ["textbox", "searchbox"].includes(explicit)) return "textbox";
    // A search box with suggestions (ARIA combobox on a text input) is typed in.
    if (explicit === "combobox" && ["text", "search", "email", "tel", "url"].includes(inputType)) return "textbox";
    if (tag === "select" || ["combobox", "listbox"].includes(explicit)) return "select";
    if (explicit === "checkbox") return "checkbox";
    if (explicit === "radio") return "radio";
    if (explicit === "switch") return "switch";
    if (explicit === "slider") return "slider";
    if (explicit === "spinbutton") return "spinbutton";
    if (explicit === "option") return "option";
    if (["tab", "menuitem"].includes(explicit)) return explicit;
    if (tag !== "input") return null;
    if (["button", "submit", "reset", "image"].includes(inputType)) return "button";
    if (inputType === "checkbox") return "checkbox";
    if (inputType === "radio") return "radio";
    if (inputType === "range") return "slider";
    if (inputType === "number") return "spinbutton";
    if (inputType === "file") return "file-input";
    return "textbox";
  }};
  {looks_clickable}
  {HOLDS_TYPED_SCRIPT}
  const booleanState = (element, property, ariaName) => {{
    const aria = element.getAttribute(ariaName);
    if (aria === "true") return true;
    if (aria === "false") return false;
    return typeof element[property] === "boolean" ? element[property] : null;
  }};
  const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT);
  let scanned = 0;
  let candidate;
  while (scanned < maxScanNodes && (candidate = walker.nextNode())) {{
    scanned += 1;
    if (scanned === expected.ordinal) break;
    candidate = null;
  }}
  if (!candidate || scanned !== expected.ordinal || !isVisible(candidate)) return result(false, "stale");
  const tag = candidate.tagName.toLowerCase();
  const inputType = tag === "input" ? (candidate.getAttribute("type") || "text").toLowerCase() : null;
  const known = canonicalRole(candidate);
  const role = (!known || known === "heading") && expected.role === "button" && looksClickable(candidate) ? "button" : known;
  const destination = role === "link"
    ? (() => {{ try {{ const url = new URL(candidate.href, window.location.href); if (!["http:", "https:"].includes(url.protocol)) return null; url.username = ""; url.password = ""; url.search = ""; url.hash = ""; return clean(url.toString(), maxDestinationChars); }} catch (_) {{ return null; }} }})()
    : null;
  const actual = {{ reference: expected.reference, ordinal: scanned, role, name: accessibleName(candidate), destination,
    disabled: role === "heading" ? null : booleanState(candidate, "disabled", "aria-disabled"),
    checked: ["checkbox", "radio", "switch"].includes(role) ? booleanState(candidate, "checked", "aria-checked") : null,
    selected: ["select", "option"].includes(role) ? booleanState(candidate, "selected", "aria-selected") : null,
    expanded: booleanState(candidate, "ariaExpanded", "aria-expanded"),
    pressed: role === "button" ? booleanState(candidate, "ariaPressed", "aria-pressed") : null,
    tag, inputType,
    contentEditable: Boolean(candidate.isContentEditable) }};
  if (JSON.stringify(actual) !== JSON.stringify(expected)) return result(false, "stale");
  if (actual.disabled === true) return result(false, "disabled");
  const customControl = !["input", "textarea", "select", "option", "a"].includes(actual.tag) && !actual.contentEditable;
  const clickCompatible = customControl && ["button", "link", "checkbox", "radio", "switch", "select", "option", "tab", "menuitem"].includes(actual.role)
    || actual.role === "button" && actual.tag === "input" && ["button", "submit", "reset", "image"].includes(actual.inputType)
    || actual.role === "link" && actual.tag === "a" && Boolean(actual.destination)
    || actual.role === "button" && actual.tag === "a"
    || ["checkbox", "radio", "switch"].includes(actual.role) && actual.tag === "input" && ["checkbox", "radio"].includes(actual.inputType);
  const fillCompatible = actual.contentEditable && actual.role === "textbox" || !actual.contentEditable && (actual.role === "textbox" && (actual.tag === "textarea"
    || actual.tag === "input" && ["text", "search", "email", "tel", "url"].includes(actual.inputType))
    || actual.role === "spinbutton" && actual.tag === "input" && actual.inputType === "number");
  if (mode === "point") {{
    if (!clickCompatible) return result(false, "incompatible");
    candidate.scrollIntoView({{ block: "center", inline: "center", behavior: "instant" }});
    const rect = candidate.getBoundingClientRect();
    const x = (Math.max(0, rect.left) + Math.min(window.innerWidth, rect.right)) / 2;
    const y = (Math.max(0, rect.top) + Math.min(window.innerHeight, rect.bottom)) / 2;
    const hit = document.elementFromPoint(x, y);
    if (!hit || !(hit === candidate || candidate.contains(hit))) return result(false, "covered");
    return {{ ok: true, reason: "ok", x, y }};
  }}
  if (mode === "submitter") {{
    // The button an Enter in this field submits its form with, if any.
    const form = actual.tag === "input" ? candidate.form : null;
    const button = form ? Array.from(form.elements).find((element) => !element.disabled
      && (element.tagName === "BUTTON" && (element.getAttribute("type") || "submit").toLowerCase() === "submit"
        || element.tagName === "INPUT" && ["submit", "image"].includes((element.getAttribute("type") || "").toLowerCase()))) : null;
    const label = button ? accessibleName(button) || clean(button.value) : "";
    return {{ ok: true, reason: "ok", label: label || null }};
  }}
  if (mode === "focus") {{
    if (!["textbox", "spinbutton", "button", "link", "checkbox", "radio", "switch", "select", "option", "tab", "menuitem", "slider"].includes(actual.role)) return result(false, "incompatible");
    candidate.scrollIntoView({{ block: "center", inline: "center", behavior: "instant" }});
    candidate.focus({{ preventScroll: true }});
    return result(document.activeElement === candidate, "failed");
  }}
  if (mode === "select") {{
    if (actual.tag !== "select" || actual.role !== "select" || candidate.multiple) return result(false, "incompatible");
    const options = Array.from(candidate.options).slice(0, 1000).filter(option => clean(option.label) === fillText && !option.disabled && !option.hidden && !option.closest("optgroup[disabled]"));
    if (options.length !== 1) return result(false, "incompatible");
    candidate.focus({{ preventScroll: true }});
    candidate.selectedIndex = options[0].index;
    candidate.dispatchEvent(new Event("input", {{ bubbles: true, composed: true }}));
    candidate.dispatchEvent(new Event("change", {{ bubbles: true, composed: true }}));
    return result(true, "ok");
  }}
  if (mode === "prepare_fill") {{
    // Focus the field and select all it holds, so the trusted text that
    // follows replaces it instead of landing where a click put the caret.
    if (!fillCompatible) return result(false, "incompatible");
    if (!actual.contentEditable && candidate.readOnly) return result(false, "disabled");
    candidate.scrollIntoView({{ block: "center", inline: "center", behavior: "instant" }});
    candidate.focus({{ preventScroll: true }});
    if (document.activeElement !== candidate) return result(false, "failed");
    if (actual.contentEditable) {{
      const selection = window.getSelection();
      if (!selection) return result(false, "failed");
      const range = document.createRange(); range.selectNodeContents(candidate);
      selection.removeAllRanges(); selection.addRange(range);
    }} else if (typeof candidate.select === "function") {{
      candidate.select();
    }}
    return result(true, "ok");
  }}
  if (mode === "value") {{
    if (!fillCompatible) return result(false, "incompatible");
    return {{ ok: true, reason: "ok", same: actual.contentEditable ? candidate.textContent === fillText : holdsTyped(candidate.value, fillText) }};
  }}
  return result(false, "incompatible");
  }} catch (_) {{
    return {{ ok: false, reason: "failed" }};
  }}
}})()"#
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> BrowserSemanticTargetRecord {
        BrowserSemanticTargetRecord {
            reference: "e2".into(),
            ordinal: 7,
            role: "button".into(),
            name: "Somar".into(),
            destination: None,
            disabled: Some(false),
            checked: None,
            selected: None,
            expanded: None,
            pressed: None,
            tag: "button".into(),
            input_type: None,
            content_editable: false,
        }
    }

    #[test]
    fn the_script_carries_its_data_as_json_and_knows_every_mode() {
        let script = element_script(
            &record(),
            ElementMode::PrepareFill,
            "a \"quoted\" </script>",
            "https://example.com/",
            12.5,
        )
        .unwrap();
        assert!(script.contains(r#"const mode = "prepare_fill";"#));
        assert!(script.contains(r#"const fillText = "a \"quoted\" </script>";"#));
        assert!(script.contains(r#""reference":"e2""#));
        for mode in [
            "point",
            "submitter",
            "focus",
            "select",
            "prepare_fill",
            "value",
        ] {
            assert!(script.contains(&format!("mode === \"{mode}\"")), "{mode}");
        }
        assert!(
            !script.contains(".click()"),
            "input goes as DevTools events, not DOM clicks"
        );
    }

    #[test]
    fn a_missing_document_identity_is_refused() {
        assert!(element_script(&record(), ElementMode::Point, "", "https://e.com/", 0.0).is_err());
        assert!(element_script(
            &record(),
            ElementMode::Point,
            "",
            "https://e.com/",
            f64::NAN
        )
        .is_err());
    }
}
