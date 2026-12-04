---
name: regra
description: Add a project rule with Dev Command Center (DCC) — something that must always hold in this project, given to every session and, with a check, checked when each turn ends. Ready templates for tests with the code, a migration with its rollback, and the changelog with an API change. Use when the person wants a project rule ("regra"), asks that something always happen, or after correcting the same mistake twice.
---

# Add a project rule

A project rule lives in `.devcommandcenter/rules/<name>.md`. Every session in the project reads it, and DCC's plugin and the DCC app both apply it. A rule with a check ("when these files change, one of those must change too") is checked with no model when each turn ends. A turn that misses it is sent back once to finish the work.

Talk to the person in their language. Write the rule's title and instruction in that language too.

## Steps

1. **Ask what the rule is for.** If they named a template below or described one, use it. If not, offer the templates in one short list plus "something else", and wait for their answer.
2. **Fit it to this project before proposing anything.** Look at the repository (`git ls-files`, the manifest files, the test and migration folders) and use the folders and file names it really has. A check whose patterns match nothing never fires.
3. **Check what already exists.** Call `dcc_rules_check` to see the rules already checked, or list `.devcommandcenter/rules/`. Do not add a rule that repeats one.
4. **Show the rule and wait for the person's OK.** Show the title, the instruction, and the check in words: "when `src/**` changes, `*.test.ts` or `tests/` must change too".
5. **Write it with `dcc_rules_add`.** Pass `title`, `instruction`, and for a check `when_changed` and `requires_changed`, each a list of patterns.
6. **Report what the tool said.** That includes where the file went, and whether the uncommitted changes already miss the rule. Remind the person to commit the file so the team gets it.

## Patterns

- Patterns are relative to the project's root.
- `*` matches inside one folder, `**` matches across folders, and `?` matches one character.
- A pattern with no `/` matches a file name anywhere, for example `*.test.ts`.
- A pattern ending in `/` matches a whole folder, for example `tests/`.
- Braces, brackets and commas are not supported. Give one pattern per item instead.
- If only some of the files should count, list the ones that do. A check has no exclusions.

## Templates

### Tests come with the code
- **Check:** when the source changes (`src/**`, `app/**`, `lib/**`, whichever exist), a test must change too.
- **Test patterns by stack:**
  - JS/TS: `*.test.*`, `*.spec.*`, `__tests__/`
  - Python: `test_*.py`, `*_test.py`, `tests/`
  - Go: `*_test.go`
  - Rust: `tests/`, and the changed `src/**/*.rs` itself when the tests live in the same file
  - Ruby: `spec/`, `test/`
- **Rust exception:** if the source file can meet the check by itself, the check never fires. In that case keep only a `tests/` requirement, or make the rule an instruction only.
- **Instruction:** "Every change to the code comes with the tests that prove it: a new test for new behaviour, an updated one for changed behaviour."

### A migration comes with its rollback
- **Find the migration tool first.**
- **When up and down are separate files**, for example `migrations/*.up.sql` and `*.down.sql`, or golang-migrate: the check is when `migrations/**/*.up.sql` changes, `migrations/**/*.down.sql` must change too.
- **When the rollback lives in the same file**, as in Rails `down`, Django and Prisma: make it an instruction only, with no check.
- **Instruction:** "Every migration can be undone: write its rollback and make sure it restores the schema exactly as it was."

### API change updates the changelog
- **Check:** when the public API changes (the routes or handlers folder, `openapi.*`, the SDK's exported files), `CHANGELOG.md` must change too. Use the changelog file the project really has.
- **Instruction:** "A change to the public API is written in the changelog: what changed, and what a client must do about it."

### Something else
- Help the person put their rule into one sentence the agent can follow.
- Add a check only when the rule says that one file must change together with another.
- Most rules are instructions only, and that is fine. Examples: "never call the payment provider in tests" or "user-facing text is in Portuguese".
