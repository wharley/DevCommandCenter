# Quick composer

On macOS, **Command + Shift + Space** opens a floating composer over the current
application while DCC is running. Change or disable the shortcut in
**Settings → Shortcuts → Quick composer**, or use **Open** there. Conflicting
shortcuts are reported without taking over the Appshots shortcut. Installations
from before this default keep the shortcut they had (Command + Shift + C unless
it was changed).

The first line says where the task goes: the project, the computer, and whether
it gets a worktree. Click any of them, or press Command + P, to choose. The
computer appears once a machine is paired in **Machines**; each computer lists its
own projects. A project that exists only on this Mac can be cloned to the
machine: choosing it creates nothing, the clone happens when you send. When this
Mac is set to be only a screen, the window opens on the machine. **Worktree** is
remembered for each project and starts on; without it the agent works in the
project's original directory and current branch, including uncommitted changes.
Linked folders come along unless you untick them.

The text field takes file and image attachments, window captures, `@` mentions of
the project's files, dictation, and the model, effort, and approval settings.
There is one draft: changing the project or the computer keeps the text. Escape
closes the open panel first and then the window, and the close button and the
global shortcut hide the window; none of them discards the draft.

Sending creates a new task and starts its session on the chosen computer.
Attachments going to a machine are uploaded before the launch starts. If the
machine does not answer, the window says so and keeps the text.

## The floating conversation

Once the first turn is accepted, the task's conversation takes the window's
place, still over the other apps. It shows how the turn is going, each step on a
line, and the agent's words; a permission is answered right in the thread
(Command + Return allows it while nothing is being written) and a finished turn
says what it changed. Its composer sends the next message, queues one while the
agent works, or stops it. **Open in DCC** and **See changes** move the task to the
main window with what was being written; a link to a file, or a command to run,
does the same. Closing the window or pressing Escape never stops the agent.

Each task has one floating window, and several can be open at once.

A task already in the list floats too: right-click it, or open its ⋯ menu, and
choose **Open in floating window**. The main window stays where it is; when both
show the same conversation, what is being written appears in both. Completing the
task or putting it on hold closes its window.

## While DCC is closed

DCC must remain running. On macOS, closing the main window hides it while the
[menu bar companion](MENU_BAR.md) remains available. **Quit DCC** / Command + Q
ends the companion surfaces too. If the menu bar fails to initialize, closing
the main window keeps the previous shutdown behavior.

## Delivery and recovery

Before creation and each subsequent step, DCC saves a launch journal under its
application data directory in `quick-composer/state.json`. It preserves the prompt,
execution choices, progress, and any known workspace/session identifiers. Revision
checks prevent two invocations from claiming the same request. The panel uses
the normal workspace/session commands and the existing MCP authentication preflight;
it does not create a separate provider runtime or bypass approval policies.

An interrupted creation or uncertain send is **never replayed automatically**.
The window puts the request back in the field and says what is known, with **Open
task** when there is one. Check it, then choose **I checked** to send again. A failure during
session startup may have persisted a session before returning an error; inspect
the task's conversations. If a creation response was lost before its identifier
was saved, find the task in the main project list. Earlier launch journals are
retained as files named by request ID when starting the next request.

## Native implementation

The window is a transparent GPUI popup (a non-activating `NSPanel` that joins
Spaces) with the card and its shadow inside; it grows downward while a menu is
open and keeps its top edge. It reuses DCC's own composer, task services, and
model picker. A launch on a machine goes through that machine's paired connection;
the launch journal stays on this Mac. The floating conversation is another such
window around the app's own conversation view, drawn compact
(`screens/conversation/float`); every composer shares one set of drafts and
choices.

## Validation

- `cargo test --lib quick_` in `apps/native` covers local and machine launches,
  cloning, interrupted launches, choosing by keyboard, and keeping the text.
- `cargo test --lib float` covers the floating conversation: its state, answering
  a permission, and handing over to the main window.
- `cargo test -p dcc-server --lib quick_composer_journal` covers journal
  persistence, revision and phase checks, and the default shortcut.
- Release validation should also check the physical shortcut from another app,
  returning focus, full-screen Spaces, multiple monitors, and a real first turn on
  this Mac and on a machine.
