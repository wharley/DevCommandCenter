---
name: status
description: Show what Dev Command Center (DCC) is doing in this project. Covers whether it works, its memory and the import of earlier conversations, the project rules and how the uncommitted changes stand, and what DCC did lately (memory brought, turns sent back for a rule, reviews). Use when the person asks whether DCC is on or working, or what it did.
---

# DCC status

1. Call `dcc_status`. It only reads and starts nothing.
2. Tell the person what it said, in their language, short and plain. Keep this order:
   - **Working or not.** Give the project and say whether DCC's backend answers. If it does not, the memory waits until the next session or prompt starts it. The rules are still checked when each turn ends.
   - **Memory.** Say whether the earlier Claude Code and Codex conversations were imported, and how many.
   - **Rules.** List each one in a line. Then say whether the uncommitted changes already meet them. If there are no rules, offer `/dcc:regra`.
   - **What DCC did here lately.** Give the counts, then the few latest events.
3. Do not invent numbers or events the tool did not give.
4. When something is off, say what it means for the person and the one thing to do about it. For example: the backend is off in the settings, or an import failed.
