#import <AppKit/AppKit.h>
#import "computer_use_chromium.h"
#import "computer_use_macos.h"

static NSMutableDictionary<NSString *, NSNumber *> *family_cache;
static NSMutableSet<NSNumber *> *legacy_pids;

static bool has_renderer_helper(NSURL *directory) {
  NSArray<NSString *> *names = [[NSFileManager defaultManager] contentsOfDirectoryAtPath:directory.path error:nil];
  for (NSString *name in names) {
    if ([name hasSuffix:@"Renderer).app"]) return true;
  }
  return false;
}

static bool bundle_is_chromium(NSURL *bundle) {
  NSURL *frameworks = [bundle URLByAppendingPathComponent:@"Contents/Frameworks" isDirectory:YES];
  if (has_renderer_helper(frameworks)) return true;
  NSArray<NSString *> *names = [[NSFileManager defaultManager] contentsOfDirectoryAtPath:frameworks.path error:nil];
  for (NSString *name in names) {
    if (![name hasSuffix:@".framework"]) continue;
    NSURL *helpers = [[frameworks URLByAppendingPathComponent:name isDirectory:YES] URLByAppendingPathComponent:@"Helpers" isDirectory:YES];
    if (has_renderer_helper(helpers)) return true;
  }
  return false;
}

bool dcc_chromium_family(pid_t pid) {
  @autoreleasepool {
    NSURL *bundle = [NSRunningApplication runningApplicationWithProcessIdentifier:pid].bundleURL;
    if (!bundle) return false;
    // The bundle path is part of the key: a recycled pid is another app.
    NSString *key = [NSString stringWithFormat:@"%d:%@", pid, bundle.path];
    @synchronized ([NSRunningApplication class]) {
      if (!family_cache) family_cache = [NSMutableDictionary dictionary];
      NSNumber *known = family_cache[key];
      if (known) return known.boolValue;
    }
    bool chromium = bundle_is_chromium(bundle);
    @synchronized ([NSRunningApplication class]) {
      family_cache[key] = @(chromium);
    }
    return chromium;
  }
}

int32_t dcc_chromium_request_legacy_ax(AXUIElementRef app, pid_t pid) {
  if (!app || !dcc_chromium_family(pid)) return DCC_COMPUTER_WEB_AX_UNSUPPORTED;
  CFStringRef attribute = CFSTR("AXEnhancedUserInterface");
  if (AXUIElementSetAttributeValue(app, attribute, kCFBooleanTrue) == kAXErrorSuccess) {
    @synchronized ([NSRunningApplication class]) {
      if (!legacy_pids) legacy_pids = [NSMutableSet set];
      [legacy_pids addObject:@(pid)];
    }
    return DCC_COMPUTER_WEB_AX_CHANGED;
  }
  return DCC_COMPUTER_WEB_AX_PENDING;
}

void dcc_chromium_release_legacy_ax(AXUIElementRef app, pid_t pid) {
  bool owned = false;
  @synchronized ([NSRunningApplication class]) {
    owned = [legacy_pids containsObject:@(pid)];
    [legacy_pids removeObject:@(pid)];
  }
  if (owned && app) AXUIElementSetAttributeValue(app, CFSTR("AXEnhancedUserInterface"), kCFBooleanFalse);
}

void dcc_chromium_flush_pending(pid_t pid, CGRect window) {
  if (CGRectIsEmpty(window) || !dcc_chromium_family(pid)) return;
  AXUIElementRef app = AXUIElementCreateApplication(pid);
  if (!app) return;
  AXUIElementSetMessagingTimeout(app, 0.25);
  AXUIElementRef hit = NULL;
  // The window's center lies in its web content for a browser tab or an
  // Electron window; the hit-test itself is what flushes.
  if (AXUIElementCopyElementAtPosition(app, (float)CGRectGetMidX(window), (float)CGRectGetMidY(window), &hit) == kAXErrorSuccess && hit) CFRelease(hit);
  CFRelease(app);
}

bool dcc_window_fully_covered(uint32_t window_id, CGRect window) {
  @autoreleasepool {
    if (window_id == 0 || CGRectIsEmpty(window)) return false;
    NSArray<NSDictionary *> *above = CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenAboveWindow | kCGWindowListExcludeDesktopElements, window_id));
    int cursor_level = (int)CGWindowLevelForKey(kCGCursorWindowLevelKey);
    NSMutableArray<NSValue *> *covers = [NSMutableArray array];
    for (NSDictionary *other in above) {
      NSNumber *alpha = other[(id)kCGWindowAlpha], *layer = other[(id)kCGWindowLayer];
      if (!alpha || !layer || alpha.doubleValue <= 0 || layer.intValue < 0 || layer.intValue >= cursor_level) continue;
      CGRect bounds = CGRectNull;
      if (!CGRectMakeWithDictionaryRepresentation((__bridge CFDictionaryRef)other[(id)kCGWindowBounds], &bounds)) continue;
      if (CGRectIntersectsRect(bounds, window)) [covers addObject:[NSValue valueWithRect:NSRectFromCGRect(bounds)]];
    }
    if (covers.count == 0) return false;
    // A 5×5 grid of points: a window counts as covered when none of them shows.
    const int steps = 5;
    CGRect inner = CGRectInset(window, 2, 2);
    for (int row = 0; row < steps; ++row) {
      for (int column = 0; column < steps; ++column) {
        CGPoint point = CGPointMake(CGRectGetMinX(inner) + CGRectGetWidth(inner) * column / (steps - 1),
                                    CGRectGetMinY(inner) + CGRectGetHeight(inner) * row / (steps - 1));
        bool hidden = false;
        for (NSValue *cover in covers) {
          if (CGRectContainsPoint(NSRectToCGRect(cover.rectValue), point)) { hidden = true; break; }
        }
        if (!hidden) return false;
      }
    }
    return true;
  }
}
