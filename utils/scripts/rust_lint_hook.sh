#!/usr/bin/env bash
# PostToolUse hook: run rustfmt --check on each new Rust file Claude
# writes, and on each tracked one whose committed version is already
# rustfmt-clean, and feed any formatting difference back to Claude.
#
# CommonClaude's post-write-lint.sh only checks Python files, and the
# submodule must not be edited, so this repository registers this
# script in .claude/settings.local.json instead.
set -euo pipefail

if ! command -v jq &>/dev/null; then
    echo "WARNING: jq is not installed; Rust lint hook skipped." >&2
    exit 0
fi

input=$(cat)
file_path=$(echo "$input" | jq -r '.tool_input.file_path // empty')

# Claude Code on Windows passes backslash paths (CommonClaude LP E4).
file_path="${file_path//\\//}"

if [[ -z "$file_path" ]] || [[ "$file_path" != *.rs ]]; then
    exit 0
fi

if [[ ! -f "$file_path" ]]; then
    exit 0
fi

if ! command -v rustfmt &>/dev/null; then
    echo "WARNING: rustfmt is not installed." >&2
    echo "Install with: rustup component add rustfmt" >&2
    exit 0
fi

# Read the edition from Cargo.toml so a single file is formatted with
# the same rules that `cargo fmt` uses for the whole crate.
repo_root="${CLAUDE_PROJECT_DIR:-$(git rev-parse --show-toplevel)}"
edition=$(
    sed -n 's/^edition *= *"\([0-9]*\)".*/\1/p' "$repo_root/Cargo.toml" \
        | head -n 1
)
edition="${edition:-2021}"

# The original code was never run through rustfmt, so most tracked
# files already differ from its output. Check a tracked file only when
# its committed version was clean; otherwise every edit would report
# the whole file. New, untracked files are always checked.
relative_path=$(
    git -C "$repo_root" ls-files --full-name -- "$file_path" 2>/dev/null \
        || true
)
# `rustfmt --check` always exits 0 on standard input, so the committed
# text is formatted and compared with itself instead.
if [[ -n "$relative_path" ]]; then
    committed=$(git -C "$repo_root" show "HEAD:$relative_path" 2>/dev/null) \
        || committed=""
    if [[ -n "$committed" ]]; then
        formatted=$(
            printf '%s\n' "$committed" \
                | rustfmt --edition "$edition" --emit stdout 2>/dev/null
        ) || formatted=""
        if [[ "$formatted" != "$committed" ]]; then
            exit 0
        fi
    fi
fi

if ! diff_output=$(rustfmt --check --edition "$edition" "$file_path" 2>&1)
then
    printf "rustfmt differences in %s:\n%s\n" "$file_path" "$diff_output" >&2
    echo "Run 'cargo fmt' before committing." >&2
    exit 2
fi

exit 0
