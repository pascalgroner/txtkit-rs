#!/usr/bin/env bash
# Starts the newest test build of this project and follows its log (tail -f).
# The build is not installed: it runs from txtkit/target/test-run, with the help file beside it.
# It uses its own settings folder, so your real settings and unsaved tabs are not touched.
#
# Usage: ./test-run.sh [--logs-only]
#   TEST_CONFIG=<folder>   settings folder, default $HOME/txtkit-test
# Build first: cd txtkit && cargo build --release
# Stop with Ctrl+C: this ends the log view, the app keeps running.
set -euo pipefail

root="$(cd "$(dirname "$0")" && pwd)"
config="${TEST_CONFIG:-$HOME/txtkit-test}"
log="$config/txtkit.log"
target="$root/txtkit/target"
run="$target/test-run"

mkdir -p "$config"
touch "$log"

if [ "${1:-}" != "--logs-only" ]; then
    newest=""
    for file in "$target"/release/txtkit "$target"/debug/txtkit "$target"/*/release/txtkit; do
        [ -f "$file" ] && [ -x "$file" ] || continue
        case "$file" in "$run"/*) continue ;; esac
        if [ -z "$newest" ] || [ "$file" -nt "$newest" ]; then newest="$file"; fi
    done
    if [ -z "$newest" ]; then
        echo "no test build found under $target (run: cd txtkit && cargo build --release)" >&2
        exit 1
    fi
    # A test copy that is still open would take over the start, and you would test the old build.
    if pgrep -f "^$run/txtkit" >/dev/null 2>&1; then
        echo "a test copy is still running: close it first (or use --logs-only)" >&2
        exit 1
    fi
    echo "test build: ${newest#"$root/"}"
    rm -rf "$run"
    mkdir -p "$run/help"
    cp "$newest" "$run/txtkit"
    python3 "$root/tools/build_help.py" --out "$run/help/txtkit-en.dochelp" >/dev/null ||
        echo "warning: the help file could not be built, F1 has no pages in this run" >&2
fi

echo "settings: $config"
echo "log:      $log (Ctrl+C ends this view)"

# The view starts before the app, so the first lines of this run are not missed. -F follows the
# new file after the app has rotated a large log.
tail -n 0 -F "$log" &
view=$!
trap 'kill "$view" 2>/dev/null || true' EXIT INT TERM

if [ "${1:-}" != "--logs-only" ]; then
    sleep 1
    # The app has no debug switch; it always logs its events and panics.
    TXTKIT_HOME="$config" nohup "$run/txtkit" >/dev/null 2>&1 &
fi
wait "$view"
