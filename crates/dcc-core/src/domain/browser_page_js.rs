//! What the page scripts share: which plain elements a person would click,
//! and whether a field holds what was typed under its own mask. The map and
//! every action script must agree, or the element reads as stale.

use super::browser_context::MAX_BROWSER_SEMANTIC_NAME_TEXT_NODES;

const MAX_NODES_INSIDE: usize = 200;

/// `looksClickable(element)`: an area with the hand cursor that says nothing
/// to accessibility (`<div onclick>`). Expects `isVisible` and `maxNameChars`
/// in scope. Only one whose whole text fits its name and that holds no other
/// control: what the risky-click check reads is all there is to click.
pub fn looks_clickable_script() -> String {
    format!(
        r#"
  const looksClickable = (element) => {{
    const controls = 'button, input, select, textarea, option, a[href], summary, iframe, [contenteditable]:not([contenteditable="false"]), [role="button"], [role="link"], [role="checkbox"], [role="radio"], [role="switch"], [role="tab"], [role="menuitem"], [role="option"], [role="combobox"], [role="listbox"], [role="textbox"], [role="searchbox"], [role="slider"], [role="spinbutton"]';
    if (!(element instanceof HTMLElement) || element === document.body || element.matches(controls)) return false;
    if (window.getComputedStyle(element).cursor !== "pointer") return false;
    const parent = element.parentElement;
    // The cursor is inherited: the outermost area with it is the one to click.
    if (!parent || window.getComputedStyle(parent).cursor === "pointer" || parent.closest(controls)) return false;
    if (element.tagName === "LABEL" && element.control && isVisible(element.control)) return false;
    // Bounded: an area larger than a button is no button.
    const inside = document.createTreeWalker(element, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    let texts = 0, chars = 0, node;
    for (let seen = 0; (node = inside.nextNode()); seen += 1) {{
      if (seen >= {MAX_NODES_INSIDE}) return false;
      if (node.nodeType === Node.ELEMENT_NODE) {{
        if (node.matches(controls) && isVisible(node)) return false;
        continue;
      }}
      const text = String(node.data || "").replace(/\s+/g, " ").trim();
      if (!text) continue;
      texts += 1; chars += text.length + 1;
      if (texts > {MAX_BROWSER_SEMANTIC_NAME_TEXT_NODES} || chars >= maxNameChars) return false;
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
    }
}
