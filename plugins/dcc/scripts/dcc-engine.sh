#!/bin/sh
# DCC's engine for the plugin of Claude Code and Codex: runs `dcc <args>`,
# downloading the engine of this plugin's version from the GitHub release on
# first use (checked against its sha256 and, on macOS, against DCC's Apple
# signature). Kept under ~/.dcc/engine/<version>/.
#
#   dcc-engine.sh mcp    the MCP server (waits for the download)
#   dcc-engine.sh hook   a hook (never waits: with no engine yet it starts the
#                        download in the background and says nothing)
#
# DCC_PLUGIN_ENGINE=/path/to/dcc runs that binary instead, and
# DCC_ENGINE_BASE_URL downloads from elsewhere (development).
set -u

REPO="wharley/DevCommandCenter"
TEAM_ID="${DCC_ENGINE_TEAM_ID:-MS7DBZ3ABD}"
here="$(cd "$(dirname "$0")/.." && pwd)"
version="$(tr -d ' \n\r' < "$here/engine-version" 2>/dev/null)"
root="${DCC_ENGINE_HOME:-$HOME/.dcc/engine}"
dir="$root/$version"
mode="${1:-}"

say() { printf '[DCC] %s\n' "$*" >&2; }

# A session the DCC app opened (DCC_AGENT_SESSION): DCC checks the rules and
# keeps the memory there itself, so a hook says nothing.
if [ "$mode" = hook ] && [ -n "${DCC_AGENT_SESSION:-}" ]; then
  cat >/dev/null
  exit 0
fi

if [ -n "${DCC_PLUGIN_ENGINE:-}" ]; then
  exec "$DCC_PLUGIN_ENGINE" "$@"
fi

case "$(uname -s)" in
  Darwin) os=macos ;;
  Linux) os=linux ;;
  *) os="" ;;
esac
case "$(uname -m)" in
  arm64 | aarch64) arch=aarch64 ;;
  x86_64 | amd64) arch=x86_64 ;;
  *) arch="" ;;
esac

sha256_of() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | cut -d' ' -f1
  else
    sha256sum "$1" | cut -d' ' -f1
  fi
}

# Downloads, checks and unpacks the engine into $dir. One at a time.
fetch() {
  [ -n "$version" ] || { say "this plugin names no engine version"; return 1; }
  [ -n "$os" ] && [ -n "$arch" ] || { say "no DCC engine for $(uname -sm) yet"; return 1; }
  mkdir -p "$root" || return 1
  lock="$root/.fetch-$version.lock"
  if ! mkdir "$lock" 2>/dev/null; then
    # Another session is downloading it; wait for that one (up to 3 min).
    i=0
    while [ -d "$lock" ] && [ "$i" -lt 180 ]; do sleep 1; i=$((i + 1)); done
    [ -x "$dir/dcc" ] && return 0
    rm -rf "$lock"
    mkdir "$lock" 2>/dev/null || return 1
  fi
  tmp="$(mktemp -d "$root/.download.XXXXXX")" || { rmdir "$lock"; return 1; }
  asset="dcc-engine_${version}_${os}_${arch}.tar.gz"
  base="${DCC_ENGINE_BASE_URL:-https://github.com/$REPO/releases/download/v$version}"
  url="$base/$asset"
  ok=1
  if curl -fsSL --retry 2 -o "$tmp/$asset" "$url" \
    && curl -fsSL --retry 2 -o "$tmp/$asset.sha256" "$url.sha256"; then
    want="$(cut -d' ' -f1 < "$tmp/$asset.sha256")"
    got="$(sha256_of "$tmp/$asset")"
    if [ -n "$want" ] && [ "$want" = "$got" ]; then
      mkdir -p "$tmp/engine" && tar -xzf "$tmp/$asset" -C "$tmp/engine" && ok=0
    else
      say "the engine download does not match its checksum; not installed"
    fi
  else
    say "could not download $url"
  fi
  if [ "$ok" = 0 ] && [ "$os" = macos ]; then
    # DCC's Apple signature on each binary, from DCC's team.
    for bin in "$tmp/engine"/*; do
      [ -f "$bin" ] || continue
      if ! codesign --verify --strict "$bin" 2>/dev/null; then
        say "$(basename "$bin") is not signed; not installed"; ok=1; break
      fi
      team="$(codesign -dv "$bin" 2>&1 | sed -n 's/^TeamIdentifier=//p')"
      if [ -n "$TEAM_ID" ] && [ "$team" != "$TEAM_ID" ]; then
        say "$(basename "$bin") is signed by $team, not DCC; not installed"; ok=1; break
      fi
    done
  fi
  if [ "$ok" = 0 ] && [ -x "$tmp/engine/dcc" ]; then
    rm -rf "$dir" && mv "$tmp/engine" "$dir"
    # Engines of other versions go.
    for old in "$root"/*; do
      [ -d "$old" ] && [ "$old" != "$dir" ] && rm -rf "$old"
    done
  fi
  rm -rf "$tmp" "$lock"
  [ -x "$dir/dcc" ]
}

if [ ! -x "$dir/dcc" ]; then
  if [ "$mode" = hook ]; then
    # A hook must not hold the session: fetch in the background, say nothing.
    ( fetch >/dev/null 2>&1 & )
    cat >/dev/null
    exit 0
  fi
  fetch || { say "DCC's engine is not installed; try again in a moment"; exit 1; }
fi

exec "$dir/dcc" "$@"
