//! What the page scripts share: which plain elements a person would click,
//! and whether a field holds what was typed under its own mask. The map and
//! every action script must agree, or the element reads as stale.

use super::browser_context::MAX_BROWSER_SEMANTIC_NAME_TEXT_NODES;

const MAX_NODES_INSIDE: usize = 200;
const MAX_STYLE_RULES: usize = 20_000;

/// `looksClickable(element)`: an area with the hand cursor that says nothing
/// to accessibility (`<div onclick>`). Expects `isVisible` and `maxNameChars`
/// in scope. Only one whose whole text fits its name and that holds no other
/// control: what the risky-click check reads is all there is to click.
pub fn looks_clickable_script() -> String {
    format!(
        r#"
  const controls = 'button, input, select, textarea, option, a[href], summary, iframe, [contenteditable]:not([contenteditable="false"]), [role="button"], [role="link"], [role="checkbox"], [role="radio"], [role="switch"], [role="tab"], [role="menuitem"], [role="option"], [role="combobox"], [role="listbox"], [role="textbox"], [role="searchbox"], [role="slider"], [role="spinbutton"]';
  const hasHand = (element) => Boolean(element) && window.getComputedStyle(element).cursor === "pointer";
  let handSelectors = null;
  const readHandSelectors = () => {{
    const found = [];
    let left = {MAX_STYLE_RULES};
    const read = (rules) => {{
      for (let index = 0; index < rules.length && left > 0; index += 1) {{
        left -= 1;
        const rule = rules[index];
        if (!rule.selectorText) {{ if (rule.cssRules) read(rule.cssRules); continue; }}
        if (rule.style?.cursor === "pointer" && !/:(hover|active)/.test(rule.selectorText)) found.push(rule.selectorText);
      }}
    }};
    for (const sheet of [...document.styleSheets, ...(document.adoptedStyleSheets || [])]) {{
      // A sheet from another site cannot be read.
      try {{ read(sheet.cssRules); }} catch (_) {{}}
    }}
    return found;
  }};
  // The cursor is inherited: whether this element asks for it itself.
  const asksForHand = (element) => {{
    if (element.style?.cursor === "pointer" || element.classList.contains("cursor-pointer")) return true;
    handSelectors ??= readHandSelectors();
    return handSelectors.some((selector) => {{ try {{ return element.matches(selector); }} catch (_) {{ return false; }} }});
  }};
  const isOneThing = (element) => {{
    // Bounded: an area larger than a button is no button.
    let hidden = false;
    const inside = document.createTreeWalker(element, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, (node) => {{
      if (node.nodeType !== Node.ELEMENT_NODE || window.getComputedStyle(node).display !== "none") return NodeFilter.FILTER_ACCEPT;
      hidden = true;
      return NodeFilter.FILTER_REJECT;
    }});
    let texts = 0, chars = 0, node;
    for (let seen = 0; (node = inside.nextNode()); seen += 1) {{
      if (seen >= {MAX_NODES_INSIDE}) return false;
      if (node.nodeType === Node.ELEMENT_NODE) {{
        if (node.matches(controls) && isVisible(node)) return false;
        continue;
      }}
      texts += 1;
      const text = String(node.data || "").replace(/\s+/g, " ").trim();
      if (!text) continue;
      chars += text.length + 1;
      // The name counts hidden texts too: one after them could be cut off it.
      if (hidden || texts >= {MAX_BROWSER_SEMANTIC_NAME_TEXT_NODES} || chars >= maxNameChars) return false;
    }}
    return true;
  }};
  const looksClickable = (element) => {{
    if (!(element instanceof HTMLElement) || element === document.body || element.matches(controls) || !hasHand(element)) return false;
    const parent = element.parentElement;
    if (!parent || parent.closest(controls)) return false;
    if (element.tagName === "LABEL" && element.control && isVisible(element.control)) return false;
    // Inside another area with the hand, only one that asks for it itself.
    if (hasHand(parent) && !asksForHand(element)) return false;
    if (!isOneThing(element)) return false;
    // The outermost one stands for what is in it.
    for (let up = parent; up && up !== document.body && hasHand(up); up = up.parentElement) {{
      if ((!hasHand(up.parentElement) || asksForHand(up)) && isOneThing(up)) return false;
    }}
    return true;
  }};"#
    )
}

/// `holdsTyped(held, typed)`: the same letters and digits, whatever the
/// field's mask put around them ("4111111111111111", "4111 1111 1111 1111").
/// Cents typed as cents must stay cents.
pub const HOLDS_TYPED_SCRIPT: &str = r#"
  const holdsTyped = (held, typed) => {
    if (held === typed) return true;
    const bare = (value) => String(value ?? "").replace(/[^\p{L}\p{N}@]/gu, "").toLowerCase();
    const cents = (value) => (/[.,](\d{1,2})\D*$/.exec(String(value ?? "")) || [])[1];
    if (!/\d/.test(typed) || bare(held) !== bare(typed)) return false;
    return !cents(typed) || cents(typed) === cents(held);
  };"#;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::browser_context::browser_context_script;

    #[test]
    fn the_map_offers_what_only_looks_clickable() {
        let map = browser_context_script();
        assert!(map.contains(looks_clickable_script().trim()));
        assert!(map.contains("|| looksClickable(element)"));
        // No other control inside, and no text its name would cut.
        assert!(map.contains("if (node.matches(controls) && isVisible(node)) return false"));
        assert!(map.contains("chars >= maxNameChars) return false"));
        // An option inside a larger clickable area is offered on its own.
        assert!(map.contains("if (hasHand(parent) && !asksForHand(element)) return false"));
    }
}
