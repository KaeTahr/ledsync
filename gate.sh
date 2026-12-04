#!/usr/bin/env bash
# Quality gate run before every commit: format, lint (Linux + Windows), test.
# No `set -e`: each step's output is captured and its status checked by hand, so the
# output is shown (filtered) before the gate stops.
set -uo pipefail
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")" || exit 1

step() {
    local name=$1
    shift
    local out status
    out=$("$@" 2>&1)
    status=$?
    # cargo's progress lines are noise; show everything else.
    grep -Ev '^\s*(Compiling|Checking|Finished|Running|Downloaded|Downloading|Updating|Locking|Adding|Blocking)\b' <<<"$out"
    if [[ $status -ne 0 ]] || grep -q '^warning: unused dependency' <<<"$out"; then
        echo "GATE FAILED: $name" >&2
        exit 1
    fi
}

step 'fmt' cargo fmt --check
step 'clippy (linux)' cargo clippy --all-targets -q -- -D warnings
targets=$(rustup target list --installed)
if ! grep -qx x86_64-pc-windows-msvc <<<"$targets"; then
    echo 'GATE FAILED: the Windows target is missing: rustup target add x86_64-pc-windows-msvc' >&2
    exit 1
fi
step 'clippy (windows)' cargo clippy --all-targets --target x86_64-pc-windows-msvc -q -- -D warnings
step 'test' cargo test -q
echo 'GATE OK'
