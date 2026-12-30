//! How a person tests a project ("Testes" beside the rules): where the app
//! runs, the flows to walk through, the test accounts' names and what is
//! never done. One file, `.devcommandcenter/testing.md`, in the repository
//! for the whole team, readable and editable by hand. An account is only a
//! name here: no password ever goes in this file.

use serde::{Deserialize, Serialize};

use super::browser::validate_browser_url;
use super::project_rules::split_list;

pub const TESTING_FILE: &str = ".devcommandcenter/testing.md";
/// What the agent suggests, waiting for the person to review it.
pub const TESTING_DRAFT_FILE: &str = ".devcommandcenter/testing.draft.md";

const TITLE: &str = "# How to test this project";

/// Where an environment's address comes from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum TestAddress {
    /// The app on this computer: what starts it and its port.
    Local { command: String, port: u16 },
    Url { url: String },
    /// The commit's deploy, as GitHub reports it for this environment.
    Deploy { environment: String },
    /// A project command that prints the address.
    Command { command: String },
}

impl Default for TestAddress {
    fn default() -> Self {
        Self::Local {
            command: String::new(),
            port: 3000,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestEnvironment {
    pub name: String,
    pub address: TestAddress,
    /// Real data: the agent only looks, and every risky click asks.
    #[serde(default)]
    pub production: bool,
}

impl TestEnvironment {
    /// The address known without asking anyone.
    pub fn url(&self) -> Option<String> {
        match &self.address {
            TestAddress::Local { port, .. } => Some(format!("http://localhost:{port}")),
            TestAddress::Url { url } => Some(url.clone()),
            TestAddress::Deploy { .. } | TestAddress::Command { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestFlow {
    pub name: String,
    /// The environment's name; empty: any.
    #[serde(default)]
    pub environment: String,
    /// A change to these asks for this test. Empty: only when it makes sense.
    #[serde(default)]
    pub when_changed: Vec<String>,
    #[serde(default)]
    pub steps: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectTesting {
    pub environments: Vec<TestEnvironment>,
    pub accounts: Vec<String>,
    pub flows: Vec<TestFlow>,
    pub never: Vec<String>,
    /// What the person wrote that is none of the above, kept as it is.
    pub notes: String,
}

/// One edit from the screen, made on the file as it is now, so it never
/// takes back what changed elsewhere in it. `previous` is the item's name
/// before the edit; empty adds a new one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "op")]
pub enum TestingChange {
    SaveEnvironment {
        previous: String,
        environment: TestEnvironment,
    },
    DeleteEnvironment {
        name: String,
    },
    SaveFlow {
        previous: String,
        flow: TestFlow,
    },
    DeleteFlow {
        name: String,
    },
    SaveNever {
        never: Vec<String>,
    },
    /// Only the name: the rest of an account never goes in this file.
    SaveAccount {
        previous: String,
        name: String,
    },
    DeleteAccount {
        name: String,
    },
    /// The agent's draft becomes the file.
    AcceptDraft,
    DiscardDraft,
}

impl ProjectTesting {
    pub fn is_empty(&self) -> bool {
        self.environments.is_empty()
            && self.accounts.is_empty()
            && self.flows.is_empty()
            && self.never.is_empty()
            && self.notes.trim().is_empty()
    }

    pub fn environment(&self, name: &str) -> Option<&TestEnvironment> {
        self.environments.iter().find(|item| same(&item.name, name))
    }

    pub fn flow(&self, name: &str) -> Option<&TestFlow> {
        self.flows.iter().find(|item| same(&item.name, name))
    }

    /// Applies `change`; the drafts' two are the store's.
    pub fn apply(&mut self, change: TestingChange) -> Result<(), String> {
        match change {
            TestingChange::SaveEnvironment {
                previous,
                mut environment,
            } => {
                environment.name = item_name(&environment.name)?;
                check_address(&environment.address)?;
                let renamed = (!previous.is_empty()).then(|| environment.name.clone());
                put(&mut self.environments, &previous, environment, |item| {
                    &item.name
                })?;
                if let Some(name) = renamed {
                    for flow in &mut self.flows {
                        if same(&flow.environment, &previous) {
                            flow.environment = name.clone();
                        }
                    }
                }
            }
            TestingChange::DeleteEnvironment { name } => {
                self.environments.retain(|item| !same(&item.name, &name));
                for flow in &mut self.flows {
                    if same(&flow.environment, &name) {
                        flow.environment.clear();
                    }
                }
            }
            TestingChange::SaveFlow { previous, mut flow } => {
                flow.name = item_name(&flow.name)?;
                flow.steps = lines(&flow.steps);
                flow.when_changed = lines(&flow.when_changed);
                if flow.steps.is_empty() {
                    return Err("a flow needs at least one step".into());
                }
                put(&mut self.flows, &previous, flow, |item| &item.name)?;
            }
            TestingChange::DeleteFlow { name } => {
                self.flows.retain(|item| !same(&item.name, &name));
            }
            TestingChange::SaveNever { never } => self.never = lines(&never),
            TestingChange::SaveAccount { previous, name } => {
                put(&mut self.accounts, &previous, item_name(&name)?, |item| item)?;
            }
            TestingChange::DeleteAccount { name } => {
                self.accounts.retain(|item| !same(item, &name));
            }
            TestingChange::AcceptDraft | TestingChange::DiscardDraft => {}
        }
        Ok(())
    }
}

fn same(left: &str, right: &str) -> bool {
    left.trim().to_lowercase() == right.trim().to_lowercase()
}

fn one_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn item_name(name: &str) -> Result<String, String> {
    let name = one_line(name);
    if name.is_empty() {
        return Err("a name is needed".into());
    }
    if name.chars().count() > 80 {
        return Err("the name is too long".into());
    }
    Ok(name)
}

fn lines(items: &[String]) -> Vec<String> {
    items
        .iter()
        .map(|item| one_line(item))
        .filter(|item| !item.is_empty())
        .collect()
}

fn check_address(address: &TestAddress) -> Result<(), String> {
    match address {
        TestAddress::Local { port: 0, .. } => Err("the port is invalid".into()),
        TestAddress::Local { .. } => Ok(()),
        TestAddress::Url { url } => validate_browser_url(url).map(|_| ()),
        TestAddress::Deploy { environment } if environment.trim().is_empty() => {
            Err("the GitHub environment is needed".into())
        }
        TestAddress::Command { command } if command.trim().is_empty() => {
            Err("the command is needed".into())
        }
        TestAddress::Deploy { .. } | TestAddress::Command { .. } => Ok(()),
    }
}

/// Puts `item` over the one named `previous`, else at the end; a name taken
/// by another item is refused.
fn put<T>(
    items: &mut Vec<T>,
    previous: &str,
    item: T,
    name: impl Fn(&T) -> &String,
) -> Result<(), String> {
    let at = items
        .iter()
        .position(|known| !previous.is_empty() && same(name(known), previous));
    let taken = items
        .iter()
        .enumerate()
        .any(|(index, known)| Some(index) != at && same(name(known), name(&item)));
    if taken {
        return Err(format!("“{}” already exists", name(&item)));
    }
    match at {
        Some(at) => items[at] = item,
        None => items.push(item),
    }
    Ok(())
}

/// The text of a list line: `- a`, `* a`, `1. a` or `1) a`.
fn list_item(line: &str) -> Option<&str> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
        return Some(rest.trim());
    }
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 {
        return None;
    }
    let rest = &line[digits..];
    rest.strip_prefix(". ")
        .or_else(|| rest.strip_prefix(") "))
        .map(str::trim)
}

fn numbered(line: &str) -> bool {
    line.trim_start().starts_with(|c: char| c.is_ascii_digit())
}

/// Reads the file. What it does not know stays in `notes`.
pub fn parse(raw: &str) -> ProjectTesting {
    let mut testing = ProjectTesting::default();
    let raw = raw.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    let mut sections: Vec<(Option<&str>, Vec<&str>)> = vec![(None, Vec::new())];
    let mut fenced = false;
    for line in raw.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        match line.strip_prefix("## ").filter(|_| !fenced) {
            Some(heading) => sections.push((Some(heading.trim()), Vec::new())),
            None => sections.last_mut().expect("one section").1.push(line),
        }
    }
    let mut notes = Vec::new();
    for (heading, body) in sections {
        let known = heading.is_some_and(|heading| read_section(heading, &body, &mut testing));
        if known {
            continue;
        }
        let text = body
            .iter()
            .filter(|line| heading.is_some() || line.trim() != TITLE)
            .copied()
            .collect::<Vec<_>>()
            .join("\n");
        let text = text.trim();
        match heading {
            Some(heading) => notes.push(format!("## {heading}\n\n{text}").trim_end().to_string()),
            None if !text.is_empty() => notes.push(text.to_string()),
            None => {}
        }
    }
    testing.notes = notes.join("\n\n");
    testing
}

/// Whether the section is one of ours; it goes into `testing` then.
fn read_section(heading: &str, body: &[&str], testing: &mut ProjectTesting) -> bool {
    if heading.eq_ignore_ascii_case("never") {
        testing.never = body
            .iter()
            .filter_map(|line| list_item(line))
            .map(str::to_string)
            .collect();
        return true;
    }
    let Some((kind, name)) = heading.split_once(':') else {
        return false;
    };
    let name = one_line(name);
    if name.is_empty() {
        return false;
    }
    let value = |key: &str| {
        body.iter()
            .filter(|line| !numbered(line))
            .filter_map(|line| list_item(line)?.split_once(':'))
            .find(|(found, _)| found.trim().eq_ignore_ascii_case(key))
            .map(|(_, value)| value.trim().trim_matches('`').to_string())
            .filter(|value| !value.is_empty())
    };
    match kind.trim().to_ascii_lowercase().as_str() {
        "environment" => {
            let address = if let Some(url) = value("url") {
                TestAddress::Url { url }
            } else if let Some(environment) = value("github-deploy") {
                TestAddress::Deploy { environment }
            } else if let Some(command) = value("url-command") {
                TestAddress::Command { command }
            } else {
                TestAddress::Local {
                    command: value("start").unwrap_or_default(),
                    port: value("port")
                        .and_then(|port| port.parse().ok())
                        .unwrap_or(3000),
                }
            };
            testing.environments.push(TestEnvironment {
                name,
                address,
                production: value("type")
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("production")),
            });
        }
        "flow" => testing.flows.push(TestFlow {
            name,
            environment: value("where").unwrap_or_default(),
            when_changed: value("when-changed")
                .map(|paths| split_list(&paths))
                .unwrap_or_default(),
            steps: body
                .iter()
                .filter(|line| numbered(line))
                .filter_map(|line| list_item(line))
                .map(str::to_string)
                .collect(),
        }),
        "account" => testing.accounts.push(name),
        _ => return false,
    }
    true
}

/// The file, as `parse` reads it back.
pub fn render(testing: &ProjectTesting) -> String {
    let mut out = format!("{TITLE}\n");
    // Text with no heading of its own goes first: after a section it would
    // read as part of it.
    let notes = testing.notes.trim();
    let at = if notes.starts_with("## ") {
        0
    } else {
        first_heading(notes)
    };
    let (intro, notes) = notes.split_at(at);
    if !intro.trim().is_empty() {
        out.push_str(&format!("\n{}\n", intro.trim()));
    }
    for environment in &testing.environments {
        out.push_str(&format!("\n## Environment: {}\n\n", environment.name));
        match &environment.address {
            TestAddress::Local { command, port } => {
                if !command.trim().is_empty() {
                    out.push_str(&format!("- start: {}\n", one_line(command)));
                }
                out.push_str(&format!("- port: {port}\n"));
            }
            TestAddress::Url { url } => out.push_str(&format!("- url: {}\n", url.trim())),
            TestAddress::Deploy { environment } => {
                out.push_str(&format!("- github-deploy: {}\n", one_line(environment)))
            }
            TestAddress::Command { command } => {
                out.push_str(&format!("- url-command: {}\n", one_line(command)))
            }
        }
        out.push_str(if environment.production {
            "- type: production\n"
        } else {
            "- type: test\n"
        });
    }
    for account in &testing.accounts {
        out.push_str(&format!("\n## Account: {account}\n"));
    }
    for flow in &testing.flows {
        out.push_str(&format!("\n## Flow: {}\n\n", flow.name));
        if !flow.environment.is_empty() {
            out.push_str(&format!("- where: {}\n", flow.environment));
        }
        if !flow.when_changed.is_empty() {
            out.push_str(&format!(
                "- when-changed: {}\n",
                flow.when_changed.join(", ")
            ));
        }
        if !flow.environment.is_empty() || !flow.when_changed.is_empty() {
            out.push('\n');
        }
        for (index, step) in flow.steps.iter().enumerate() {
            out.push_str(&format!("{}. {step}\n", index + 1));
        }
    }
    if !testing.never.is_empty() {
        out.push_str("\n## Never\n\n");
        for item in &testing.never {
            out.push_str(&format!("- {item}\n"));
        }
    }
    if !notes.is_empty() {
        out.push_str(&format!("\n{notes}\n"));
    }
    out
}

/// Where the first `## ` outside a code block starts, else the end.
fn first_heading(text: &str) -> usize {
    let (mut at, mut fenced) = (0, false);
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && line.starts_with("## ") {
            return at;
        }
        at += line.len();
    }
    text.len()
}

/// What every agent is told on every turn: that the file exists, what it
/// covers and when to use it. The steps come with the test itself.
pub fn render_block(testing: &ProjectTesting) -> String {
    if testing.is_empty() {
        return String::new();
    }
    let mut out = format!(
        "## How to test this project (managed by Dev Command Center: edit it in DCC › Skills › Tests)\n\nAfter a change a person would notice, test it yourself as that person would: call `dcc_test_start`, walk through the flow in the Browser, then `dcc_test_report`. Keep the test as small as the change. The steps are in `{TESTING_FILE}`.\n"
    );
    if !testing.flows.is_empty() {
        out.push_str("\nFlows:\n");
        for flow in &testing.flows {
            out.push_str(&format!("- {}", flow.name));
            if !flow.when_changed.is_empty() {
                let paths: Vec<String> = flow
                    .when_changed
                    .iter()
                    .map(|path| format!("`{path}`"))
                    .collect();
                out.push_str(&format!(": when {} changes", paths.join(", ")));
            }
            out.push('\n');
        }
    }
    if !testing.never.is_empty() {
        out.push_str("\nNever, in any environment:\n");
        for item in &testing.never {
            out.push_str(&format!("- {item}\n"));
        }
    }
    out
}

#[cfg(test)]
#[path = "project_testing_tests.rs"]
mod tests;
