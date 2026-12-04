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
- **What DCC did, on request.** `/dcc:status` (`dcc_status`) says whether DCC works in the
  project, how the memory and its import stand, the rules and how your changes meet them, and
  what DCC did there lately: memory brought to prompts, turns kept, turns sent back for a rule,
  reviews.
- **DCC's reviewer.** `dcc_review_changes` gives a separate, read-only review of the changes, with
  the project's rules, before the work is called done.

Everything runs on your machine. The first time, the plugin downloads DCC's engine for its own
version from this repository's release (checked against its checksum and DCC's Apple
signature) into `~/.dcc/engine/`. If the DCC app is open, the plugin uses it; otherwise it starts
a small background server (`dcc serve --plugin`) that only holds the memory and the reviewer.
The reviewer runs on your own Claude Code or Codex login.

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

macOS (Apple silicon and Intel) for now.
