//! Secrets ai-memory's own rules let through, hidden before it stores
//! anything: keys pasted as JSON or in a sentence ("accessToken": "…",
//! "senha: …") and the shapes of services its rules do not name. A project's
//! memory also goes to the person's machines (`http_api::memory_exchange`),
//! which hide the same.
//!
//! A value needs a digit near its start, so a path, a type or a sentence
//! after one of these words stays as it was.

use std::path::Path;

/// Read by ai-memory as a list.
const VARIABLE: &str = "AI_MEMORY_SANITIZE__EXTRA_PATTERNS";

/// With no quote or backslash: they go inside quotes in the variable.
const PATTERNS: &[&str] = &[
    // accessToken, refresh_token, client-secret, API key…
    "(?i)[a-z0-9_-]*(?:access|refresh|auth|api|client|app|webhook|shared|private|integration)\
     [ _-]?(?:token|secret|key)[[:punct:] ]{1,8}[a-z_-]{0,12}[0-9][a-z0-9_+=-]{14,}",
    // Any other …Token, its value longer than an order's or a session's id.
    "(?i)[a-z0-9_-]+token[[:punct:] ]{1,8}[a-z_-]{0,12}[0-9][a-z0-9_+=-]{20,}",
    // secret: …, segredo é …
    "(?i)(?:secret|segredo)[[:punct:] ]{1,8}(?:(?:é|eh|is)[[:punct:] ]{1,4})?\
     [a-z_-]{0,12}[0-9][a-z0-9_+=-]{14,}",
    // senha: …, password = …
    "(?i)(?:senha|password|passwd|pwd)[*` ]{0,3}(?:[:=]|é |eh |is )[[:punct:] ]{0,4}\
     [^[:space:]]{0,24}[0-9@#$%&!][^[:space:]]{3,64}",
    // Shopify, Stripe, Mercado Pago, GitLab, npm, Resend, SendGrid.
    "shp(?:at|ss|ca|pa)_[0-9a-fA-F]{32}",
    "(?:sk|rk)_test_[A-Za-z0-9]{16,}",
    "whsec_[A-Za-z0-9+/=]{20,}",
    "(?:APP_USR|TEST)-[0-9]{6,}-[0-9a-zA-Z-]{16,}",
    "glpat-[A-Za-z0-9_-]{20,}",
    "npm_[A-Za-z0-9]{36}",
    "re_[A-Za-z0-9]{8}_[A-Za-z0-9]{20,}",
    "SG[.][A-Za-z0-9_-]{20,}[.][A-Za-z0-9_-]{20,}",
];

/// The variable for the ai-memory DCC runs on `data_dir`; none where the
/// person wrote rules of their own in its `config.toml`, which it would
/// replace.
pub(crate) fn setting(data_dir: &Path) -> Option<(&'static str, String)> {
    let config = std::fs::read_to_string(data_dir.join("config.toml")).unwrap_or_default();
    let own = config.lines().any(|line| {
        line.trim()
            .strip_prefix("extra_patterns")
            .is_some_and(|rest| rest.replace([' ', '='], "") != "[]")
    });
    (!own).then(|| (VARIABLE, format!("[\"{}\"]", PATTERNS.join("\",\""))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hides(text: &str) -> bool {
        PATTERNS
            .iter()
            .any(|pattern| regex::Regex::new(pattern).unwrap().is_match(text))
    }

    #[test]
    fn pasted_secrets_are_hidden() {
        for text in [
            r#""shopAccessToken":"a1b2c3d4e5f6a7b8c9d0a1b2c3d4e5f6""#,
            "refreshToken: 9f8e7d6c5b4a39281706f5e4d3c2b1a0",
            "client_secret = Zk3Jd82hsPq0LmN4vX7b",
            r#""trackerToken": "4sKq9ZtB2mXc7Lw0PvN5RdY8""#,
            "o secret é 7hK2mQ9xV4pL8nR3tW6y",
            "segredo: `7hK2mQ9xV4pL8nR3tW6y`",
            "a senha é Casa2026x",
            "senha: `Abc#12345`",
            &format!("shpat_{}", "0a".repeat(16)),
            &format!("whsec_{}", "Ab1".repeat(10)),
        ] {
            assert!(hides(text), "{text}");
        }
    }

    #[test]
    fn what_only_talks_about_them_stays() {
        for text in [
            "a chave da API: src/app/api/public/quote/route.ts",
            "accessToken: string; refreshToken?: string",
            "client_secret: process.env.CLIENT_SECRET_NAME",
            "a senha é obrigatória no cadastro",
            "password: z.string().min(1)",
            "troque o token de acesso em 2 dias",
            "orderToken=A-12ABC34DE5678901",
            "app key: nome-da-loja-de-teste-em-homologacao",
        ] {
            assert!(!hides(text), "{text}");
        }
    }

    #[test]
    fn the_persons_own_rules_are_not_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let (name, value) = setting(dir.path()).unwrap();
        assert_eq!(name, "AI_MEMORY_SANITIZE__EXTRA_PATTERNS");
        let read: Vec<String> = serde_json::from_str(&value).unwrap();
        assert_eq!(read, PATTERNS);
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "[sanitize]\nextra_patterns = []\n").unwrap();
        assert!(setting(dir.path()).is_some());
        std::fs::write(&config, "[sanitize]\nextra_patterns = [\"acme-[0-9]+\"]\n").unwrap();
        assert!(setting(dir.path()).is_none());
    }
}
