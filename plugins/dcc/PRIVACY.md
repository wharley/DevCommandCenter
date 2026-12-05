# Privacy — Dev Command Center plugin for Claude Code and Codex

Last updated: 2026-12-04

The Dev Command Center (DCC) plugin runs on your computer. It has no account and no server of its
own, sends no telemetry or analytics, and its authors receive nothing you do with it.

## What it reads

- The project you open: its files, its uncommitted Git changes, its rules in
  `.devcommandcenter/rules/` and its team decisions in `.devcommandcenter/decisions/`.
- What you type and the agent's final answer in each turn, which Claude Code or Codex hands to
  the plugin's hooks.
- The first time it runs in a project, your earlier Claude Code and Codex conversations in that
  project, from their logs on your computer (`~/.claude/projects/`, `~/.codex/sessions/`). It
  keeps only what you typed and each final answer. It skips conversations run by scripts,
  subagents and the DCC app.

## What it keeps, and where

Everything stays on your computer:

- The project's memory (your prompts, the agent's final answers, the notes you or the agent
  keep) in DCC's data folder: `~/Library/Application Support/com.devcommandcenter.app` on macOS,
  `~/.local/share/com.devcommandcenter.app` on Linux. It stays there until you delete it.
- A picture of the files changed in each turn, to know what the turn changed. It is deleted
  after 7 days.
- A short record of what the plugin did in each project, for `/dcc:status`. Only the newest
  entries are kept.
- The plugin's engine, in `~/.dcc/engine/`, and the local API settings in
  `~/.dcc/http-config.json`.

Delete these folders to remove everything the plugin kept. Uninstalling the plugin does not
delete them.

## What goes over the network

- **The engine download.** Once per version, the plugin downloads its engine from this
  project's GitHub releases (`github.com` and GitHub's download host). It checks the download's
  checksum, and on macOS the developer's Apple signature, before it runs it. GitHub sees the
  request as it sees any download.
- **Local only.** The engine's server and the memory listen on `127.0.0.1` and accept nothing
  from other computers.
- **The reviewer.** When you or the agent ask for a review (`dcc_review_changes`), the engine
  runs your own Claude Code or Codex with the changes under review and the project's rules.
  That run goes to Anthropic or OpenAI under your account and their privacy terms, like any
  prompt you send them. Nothing else in the plugin calls a model.

## Children

The plugin is a tool for software developers and is not directed at children under 18.

## Changes and contact

Changes to this policy are made in this file, in the project's public repository, with the date
above. Questions and requests:
[github.com/wharley/DevCommandCenter/issues](https://github.com/wharley/DevCommandCenter/issues).
