//! A line a source wrote to wake its agent, from before sources left DCC
//! (they are DCC Bot's now). Conversations keep them, so they still read as
//! one short line ("Fonte · Slack: menções a mim") instead of the whole
//! prompt it was; nothing writes one anymore.

pub const SOURCE_MARK: &str = "[DCC] Source";

/// What the source watched and its connector, when `text` is such a line.
pub fn source_request(text: &str) -> Option<(&str, &str)> {
    let rest = text
        .strip_prefix(SOURCE_MARK)?
        .trim_start()
        .strip_prefix('"')?;
    let (watch, rest) = rest.split_once("\" (")?;
    let (connector, _) = rest.split_once("):")?;
    Some((watch, connector))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_sources_line_reads_as_what_it_watched() {
        let line = "[DCC] Source \"menções a mim\" (Slack): 2 new item(s).\n\n- oi";
        assert_eq!(source_request(line), Some(("menções a mim", "Slack")));
        assert_eq!(source_request("[DCC] Routine \"x\""), None);
        assert_eq!(source_request("oi"), None);
    }
}
