---
name: decisao
description: Write down a team decision with Dev Command Center (DCC) — a choice this project's team made and why, committed with the code so every session and every colleague gets it. Use when the person says something was decided ("decidimos", "a partir de agora", "vamos usar X em vez de Y"), asks to record a decision ("decisão"), or when a choice made in this conversation will matter to the next person who touches this code.
---

# Write down a team decision

A team decision lives in `.devcommandcenter/decisions/<name>.md`, in the repository. It goes in the commit with the change it came from, so a colleague who pulls has it and reviews it in the pull request. Every session in the project gets the list of decisions when it starts. The project's memory brings each one back when a prompt is about its subject, in DCC's tasks and in the plugin.

Talk to the person in their language. Write the decision in that language too.

## What is a decision, and what is not

- **A decision:** a choice with a reason that the next person must know before changing that code. For example, "prices are kept in cents, because of rounding at checkout", or "jobs run on Trigger.dev, not on our own Redis queue".
- **Not a decision:**
  - What only this session or this machine needs, such as a pitfall found or where something is. Use `dcc_memory_remember` for that.
  - What must always hold and can be checked, such as tests coming with the code. That is a rule: use `/dcc:regra`.
  - What the code or the Git history already says by itself.

## Steps

1. **Find the decision.** Take it from what the person said or from what was settled in this conversation. If it is unclear what was decided, ask one short question.
2. **Check what already exists.** List `.devcommandcenter/decisions/` and read the decisions near the subject.
   - If one already says the same, do not add another.
   - If one says the opposite or is outdated, the new decision **replaces** it. Pass its file name (without `.md`) as `replaces`. The old file stays as history and stops being given to sessions.
3. **Show the decision and wait for the person's OK.** Show:
   - the title;
   - the decision in a sentence or two, with the most important sentence first, because sessions see only the first sentence in the list;
   - the reason, and what was weighed against it;
   - what it replaces, if anything.
4. **Write it with `dcc_decision_add`.** Pass `title`, `decision`, `why`, and `replaces` when it replaces one.
5. **Report what the tool said.** That includes where the file went and whether it is in the memory. Remind the person to commit the file with the change so the team gets it.

## Writing it well

- One decision per file. Two choices are two decisions.
- Name the files, folders or parts of the product it covers, so the memory finds it when someone works there.
- Keep it short: a few sentences. Link a longer document instead of copying it.
- No secrets, tokens or personal data: the file goes to the repository.
