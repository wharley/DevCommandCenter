//! The hook's side of `dcc_infra::ai_memory_relevance`: the recall route
//! answers JSON (`{"hits": [...]}`, each with `sessionId`).

use dcc_infra::ai_memory_relevance::{content_words, is_relevant};
use serde_json::{json, Value};

/// `answer` with only the hits worth reading for `prompt`, outside `session`.
pub fn relevant(prompt: &str, session: &str, answer: &Value) -> Value {
    let wanted = content_words(prompt);
    let hits: Vec<Value> = answer["hits"]
        .as_array()
        .map(|hits| {
            hits.iter()
                .filter(|hit| hit["sessionId"].as_str() != Some(session))
                .filter(|hit| is_relevant(&wanted, hit["title"].as_str(), hit["snippet"].as_str()))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    json!({ "hits": hits })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_keeps_only_what_matched_outside_the_session() {
        let answer = json!({ "hits": [
            { "title": "t", "snippet": "<mark>release</mark> <mark>0.3.15</mark>", "sessionId": "now" },
            { "title": "t", "snippet": "<mark>release</mark> <mark>0.3.15</mark>", "sessionId": "old" },
            { "title": "t", "snippet": "<mark>pode</mark> <mark>release</mark>", "sessionId": "old" },
        ]});
        let kept = relevant("release 0.3.15 publicada", "now", &answer);
        assert_eq!(kept["hits"].as_array().unwrap().len(), 1);
        assert_eq!(kept["hits"][0]["sessionId"], "old");
    }
}
