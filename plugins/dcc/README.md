# Dev Command Center for Claude Code and Codex

The parts of [Dev Command Center](https://github.com/wharley/DevCommandCenter) that make an
agent's work land well, inside the app you already use:

- **Project memory.** What earlier sessions in this project decided and found comes back with
  each prompt, and every turn is kept for the next ones. The agent can also search it
  (`dcc_memory_recall`) and keep a note (`dcc_memory_remember`). The first time it runs in a
  project, it brings in the conversations you already had there in Claude Code and Codex (what
  you typed and each final answer, read from their logs on your machine), so the memory is
  useful from the first prompt.
- **Project rules, checked when a turn ends.** Rules live in `.devcommandcenter/rules/*.md`.
  When what the turn changed breaks one (for example, code without its test), the agent is sent
  back once to fix it; if it still does not, you are told. Changes you had before the prompt do
  not count against the turn. `/dcc:regra` adds one with you, from ready templates (tests with
  the code, a migration with its rollback, the changelog with an API change) fitted to the
  project's folders, and writes it once you agree (`dcc_rules_add`).
- **Team decisions, in the repository.** A choice the team made and why ("prices are kept in
  cents, because of rounding at checkout") goes in `.devcommandcenter/decisions/`, one file each,
  committed with the change it came from: a colleague who pulls has it. Every session starts with
  the list of decisions in force, and the memory brings each one back when a prompt is about its
  subject. `/dcc:decisao` writes one with you, once you agree (`dcc_decision_add`); a newer one can
  replace an older one, which stays as history.
- **What DCC did, on request.** `/dcc:status` (`dcc_status`) says whether DCC works in the
  project, how the memory and its import stand, the rules and how your changes meet them, and
  what DCC did there lately: memory brought to prompts, turns kept, turns sent back for a rule,
  reviews.
- **DCC's reviewer.** `dcc_review_changes` gives a separate, read-only review of the changes, with
  the project's rules, before the work is called done.

The first time you prompt in a project, the agent's reply opens with one line saying DCC is on there
and what it found: the memory's import, the rules and the team's decisions.

Everything runs on your machine. The first time, the plugin downloads DCC's engine for its own
version from this repository's release (checked against its checksum and DCC's Apple
signature) into `~/.dcc/engine/`. If the DCC app is open, the plugin uses it; otherwise it starts
a small background server (`dcc serve --plugin`) that only holds the memory and the reviewer.
The reviewer runs on your own Claude Code or Codex login.

## What it runs, fetches and sends

- **Runs.** `scripts/dcc-engine.sh` is the plugin's one command: its hooks (SessionStart,
  UserPromptSubmit, Stop) and its MCP server all go through it to DCC's engine, `dcc`. The engine
  may start its server (`dcc serve --plugin`) and the memory (`ai-memory`), both listening only on
  `127.0.0.1`, with no relay, no scheduled agents and no background model work.
- **Fetches.** The engine, once per version, from this repository's GitHub releases. The
  download's sha256 is checked, and on macOS each binary must carry DCC's Apple signature.
  Nothing else is downloaded or installed.
- **Reads.** The project's files and uncommitted changes, what you type and each final answer,
  and, once per project, your earlier Claude Code and Codex conversations there, from their
  local logs.
- **Sends.** Nothing to DCC's authors: no account, telemetry or analytics. Only a review you
  ask for leaves your machine, through your own Claude Code or Codex, to Anthropic or OpenAI.
- **Keeps.** The project's memory and DCC's state in DCC's data folder on your machine, until you
  delete it.

Details: [privacy policy](PRIVACY.md) and [terms of use](TERMS.md).

## Install

Claude Code (terminal, or the Code tab of the Claude desktop app):

```
/plugin marketplace add wharley/DevCommandCenter
/plugin install dcc@devcommandcenter
```

Codex:

```
codex plugin marketplace add wharley/DevCommandCenter
codex plugin add dcc@devcommandcenter
```

Codex asks you to review and trust a plugin's hooks before they run (`/hooks` in the CLI,
**Settings › Hooks** in the app).

macOS (Apple silicon and Intel) and Linux (x86_64 and arm64, glibc 2.35 or newer: Ubuntu 22.04,
Debian 12 and later, servers included).

## Other tools (MCP)

Cursor, Gemini CLI, VS Code and any other tool that speaks MCP get DCC's tools: the memory
(`dcc_memory_recall`, `dcc_memory_remember`), the rules (`dcc_rules_check`, `dcc_rules_add`), the team's
decisions (`dcc_decision_add`), the reviewer (`dcc_review_changes`) and `dcc_status`. They have no hooks DCC can use, so the memory
does not come with each prompt by itself and the rules are not checked when a turn ends: ask the
agent to use the tools. The reviewer still runs on your Claude Code or Codex login.

Put the plugin's folder in `~/.dcc/plugin` once (again to update it):

```
mkdir -p ~/.dcc/plugin && curl -fsSL https://github.com/wharley/DevCommandCenter/releases/latest/download/dcc-plugin.tar.gz | tar -xz -C ~/.dcc/plugin --strip-components=1
```

Then add the server. The tools work on the folder named in `DCC_PROJECT_DIR`, else the folder
the tool starts the server in.

Cursor (`~/.cursor/mcp.json`, or `.cursor/mcp.json` in a project):

```json
{
  "mcpServers": {
    "dcc": {
      "command": "sh",
      "args": ["-c", "exec sh \"$HOME/.dcc/plugin/scripts/dcc-engine.sh\" mcp"],
      "env": { "DCC_PROJECT_DIR": "${workspaceFolder}" }
    }
  }
}
```

VS Code (`.vscode/mcp.json`):

```json
{
  "servers": {
    "dcc": {
      "type": "stdio",
      "command": "sh",
      "args": ["-c", "exec sh \"$HOME/.dcc/plugin/scripts/dcc-engine.sh\" mcp"],
      "env": { "DCC_PROJECT_DIR": "${workspaceFolder}" }
    }
  }
}
```

Gemini CLI (`~/.gemini/settings.json`; it starts the server in the folder you run `gemini` in):

```json
{
  "mcpServers": {
    "dcc": {
      "command": "sh",
      "args": ["-c", "exec sh \"$HOME/.dcc/plugin/scripts/dcc-engine.sh\" mcp"]
    }
  }
}
```

The project rules in `.devcommandcenter/rules/` are plain files: to have such a tool follow them
on every request, point its instruction file (`AGENTS.md`, `GEMINI.md`, Cursor's rules) at
that folder.
