//! A Slack thread someone pasted ("olha esse fio e resolve"): the link
//! `https://acme.slack.com/archives/C0ALF3UJTD4/p1795111864779439`, a
//! reply's link inside the thread (`?thread_ts=…&cid=…`) or Slack's own
//! `<link|label>`. Slack is an entry only when it is called this way: the
//! task keeps the thread, and at delivery the reply goes to that same
//! thread (`slack_send_message` with `channel_id` and `thread_ts`), as a
//! card the person sends.

/// The thread a link points to.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlackThread {
    /// The link as it was pasted.
    pub url: String,
    pub channel: String,
    /// The thread's first message (`1795111864.779439`).
    pub ts: String,
}

/// `p1795111864779439` → `1795111864.779439`.
fn ts_of(permalink: &str) -> Option<String> {
    let digits = permalink.strip_prefix('p')?;
    if digits.len() <= 10 || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(format!("{}.{}", &digits[..10], &digits[10..]))
}

fn parse(url: &str) -> Option<SlackThread> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    if !host.ends_with(".slack.com") {
        return None;
    }
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let mut parts = path.trim_end_matches('/').split('/');
    if parts.next()? != "archives" {
        return None;
    }
    let channel = parts.next()?.to_string();
    let own = ts_of(parts.next()?)?;
    if channel.is_empty() || !channel.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    // A reply's link: the thread is its parent.
    let parent = query.split('&').find_map(|pair| {
        let ts = pair.strip_prefix("thread_ts=")?;
        let valid = ts.split_once('.').is_some_and(|(seconds, micros)| {
            !seconds.is_empty()
                && !micros.is_empty()
                && seconds
                    .chars()
                    .chain(micros.chars())
                    .all(|c| c.is_ascii_digit())
        });
        valid.then(|| ts.to_string())
    });
    Some(SlackThread {
        url: url.to_string(),
        channel,
        ts: parent.unwrap_or(own),
    })
}

/// The first Slack thread `text` links to.
pub fn slack_thread(text: &str) -> Option<SlackThread> {
    text.match_indices("https://").find_map(|(at, _)| {
        let end = text[at..]
            .find(|c: char| c.is_whitespace() || matches!(c, '>' | '|' | ')' | ']' | '"' | '\''))
            .map_or(text.len(), |len| at + len);
        let url = text[at..end].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        parse(url)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_thread_is_read_from_the_text() {
        let thread =
            slack_thread("olha esse fio e resolve: https://acme.slack.com/archives/C0ALF3UJTD4/p1795111864779439.")
                .unwrap();
        assert_eq!(thread.channel, "C0ALF3UJTD4");
        assert_eq!(thread.ts, "1795111864.779439");
        assert_eq!(
            thread.url,
            "https://acme.slack.com/archives/C0ALF3UJTD4/p1795111864779439"
        );
    }

    #[test]
    fn a_reply_link_points_to_its_thread() {
        let thread = slack_thread(
            "<https://acme.slack.com/archives/C0ALF3UJTD4/p1795111999000100?thread_ts=1795111864.779439&cid=C0ALF3UJTD4|fio>",
        )
        .unwrap();
        assert_eq!(thread.ts, "1795111864.779439");
        assert_eq!(thread.channel, "C0ALF3UJTD4");
    }

    #[test]
    fn anything_else_is_no_thread() {
        assert_eq!(slack_thread("sem link nenhum"), None);
        assert_eq!(slack_thread("https://github.com/acme/app/pull/12"), None);
        assert_eq!(
            slack_thread("https://acme.slack.com/archives/C0ALF3UJTD4"),
            None
        );
        assert_eq!(
            slack_thread("https://evil.com/acme.slack.com/archives/C1/p1795111864779439"),
            None
        );
        // The second link is the thread.
        let thread = slack_thread(
            "veja https://github.com/x e https://acme.slack.com/archives/C1/p1795111864779439",
        )
        .unwrap();
        assert_eq!(thread.channel, "C1");
    }
}
