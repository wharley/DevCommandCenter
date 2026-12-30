//! How the project is tested (Skills › Testes): read with the rest of the
//! checkout (`skills_checkout`), each edit sent to the computer that has it
//! (`/api/v1/testing/change`), and what the page asks of an agent: to write
//! the draft, or to test a flow now.

use dcc_core::domain::project_testing::{TESTING_DRAFT_FILE, TestAddress, TestingChange};
use serde_json::json;

use super::desktop_api::{ApiError, DesktopApi};

/// One item per line, as the forms write lists of sentences.
pub fn lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| {
            let line = line.trim();
            // "1. " and "- " typed by habit are not part of the step.
            let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
            let line = if digits.len() < line.len() {
                digits.strip_prefix(['.', ')']).unwrap_or(line)
            } else {
                line.strip_prefix("- ").unwrap_or(line)
            };
            line.trim().to_string()
        })
        .filter(|line| !line.is_empty())
        .collect()
}

/// The address as a person reads it: `localhost:3000`, `loja.com/entrar`.
pub fn address_label(address: &TestAddress) -> String {
    match address {
        TestAddress::Local { port, .. } => format!("localhost:{port}"),
        TestAddress::Url { url } => url
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string(),
        TestAddress::Deploy { environment } => environment.clone(),
        TestAddress::Command { command } => command.clone(),
    }
}

/// "Montar com o agente": the draft goes to its own file, which the person
/// reviews on the page before it is worth anything.
pub fn draft_prompt(language: &str) -> String {
    format!(
        r#"Work out how a person would test this project, and write a draft for me to review in `{TESTING_DRAFT_FILE}`. Do not change anything else and do not commit.

Read what the project already says (README, package scripts, docker files, CI, existing e2e tests, routes) before writing. Write only what you found; leave out what you would have to guess, and tell me what is missing. Write names, steps and limits in {language}. Never write a password, a key or a real person's data.

Use exactly this shape, with its headings and keys in English:

```markdown
# How to test this project

## Environment: Local

- start: yarn dev
- port: 3000
- type: test

## Account: A name only, when the app has a sign-in

## Flow: A short name for what a person does

- where: Local
- when-changed: src/checkout/**, src/payments/**

1. One thing the person does.
2. What they must see at the end.

## Never

- What must not be done while testing
```

An address on the web takes one line instead of start and port: `- github-deploy: Preview` when a service deploys each commit and reports it to GitHub (the value is the environment's name there), `- url: https://…` for a fixed one, or `- url-command: …` for a project command that prints it. A live site is `- type: production`. At most 5 flows, the ones that hurt most when they break, with 3 to 7 steps each. When it is ready, tell me it is in Skills › Tests, waiting for my review."#
    )
}

impl DesktopApi {
    pub fn testing_change(
        &self,
        root: &str,
        task: &str,
        change: &TestingChange,
    ) -> Result<(), ApiError> {
        self.post(
            "/api/v1/testing/change",
            &json!({ "checkoutRoot": root, "workspaceId": task, "change": change }),
        )
        .map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_come_one_per_line_without_their_marks() {
        let steps = lines("1. Abrir o carrinho\n\n 2) Pagar \n- Ver o pedido\n3 parcelas\n");
        assert_eq!(
            steps,
            ["Abrir o carrinho", "Pagar", "Ver o pedido", "3 parcelas"]
        );
    }

    #[test]
    fn the_shape_the_agent_is_given_is_the_one_dcc_reads() {
        let prompt = draft_prompt("português");
        let start = prompt.find("```markdown\n").unwrap() + "```markdown\n".len();
        let end = prompt[start..].find("```").unwrap() + start;
        let read = dcc_core::domain::project_testing::parse(&prompt[start..end]);
        assert_eq!(read.environments.len(), 1, "{read:?}");
        assert_eq!(address_label(&read.environments[0].address), "localhost:3000");
        assert_eq!((read.accounts.len(), read.never.len()), (1, 1));
        let flow = &read.flows[0];
        assert_eq!((flow.environment.as_str(), flow.steps.len()), ("Local", 2));
        assert_eq!(flow.when_changed.len(), 2);
        assert!(read.notes.is_empty(), "{:?}", read.notes);
    }

    #[test]
    fn an_address_reads_without_its_scheme() {
        let url = |url: &str| TestAddress::Url { url: url.into() };
        assert_eq!(address_label(&url("https://loja.test/")), "loja.test");
        let deploy = TestAddress::Deploy { environment: "Preview".into() };
        assert_eq!(address_label(&deploy), "Preview");
    }
}
