#pragma once

#include <ApplicationServices/ApplicationServices.h>
#include <stdbool.h>
#include <stdint.h>

// Chromium and Electron apps (Chrome, Dia, Arc, Brave, Edge, Slack, VS Code…)
// need three things native apps do not: a legacy accessibility opt-in when the
// modern one is refused, a nudge so a covered window's accessibility tree is
// current, and a warning that a covered window's pixels are old.
//
// Technique ported from trycua/cua (MIT), cua-driver platform-macos
// ax/enablement.rs and ax/bindings.rs.

// A renderer helper (`… Helper (Renderer).app`) in the app's bundle marks it as
// Chromium or Electron. Cached per process.
bool dcc_chromium_family(pid_t pid);

// After `AXManualAccessibility` came back unsupported: asks a Chromium app for
// its web tree through `AXEnhancedUserInterface`. Returns
// DCC_COMPUTER_WEB_AX_CHANGED when the app took it (restore with
// dcc_chromium_release_legacy_ax), DCC_COMPUTER_WEB_AX_PENDING when the app
// refused the write (Chrome does, yet builds its tree about two seconds later
// as long as nobody asks again), DCC_COMPUTER_WEB_AX_UNSUPPORTED for any app
// that is not Chromium: native apps switch to screen-reader mode for good.
int32_t dcc_chromium_request_legacy_ax(AXUIElementRef app, pid_t pid);
// Switches the legacy attribute off again, only where DCC switched it on.
void dcc_chromium_release_legacy_ax(AXUIElementRef app, pid_t pid);

// Chromium sends a page's accessibility changes on a rendering pass, and a
// covered window gets none: reads keep returning the tree from before the last
// action. Any accessibility request to the page makes it send what is pending
// first; a hit-test changes nothing on the page. No-op for other apps.
void dcc_chromium_flush_pending(pid_t pid, CGRect window);

// Whether other on-screen windows cover the whole of `window` (screen points).
bool dcc_window_fully_covered(uint32_t window_id, CGRect window);
